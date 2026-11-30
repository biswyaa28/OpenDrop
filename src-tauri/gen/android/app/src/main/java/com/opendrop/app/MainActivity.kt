package com.opendrop.app

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.Parcelable
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import android.view.WindowManager
import android.webkit.JavascriptInterface
import android.webkit.MimeTypeMap
import android.webkit.PermissionRequest
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.security.MessageDigest
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

/**
 * OpenDrop's Android shell.
 *
 * Beyond the Tauri webview lifecycle this activity owns five native concerns:
 * a Wi-Fi multicast lock for mDNS, camera access for QR pairing, a transfer
 * wake-lock flag, content:// URI staging for the Tauri file picker, and the
 * system Share Sheet receiver.
 *
 * The helpers below are exposed synchronously to JavaScript as
 * `window.OpenDropAndroid`.
 */
class MainActivity : TauriActivity() {
  private var multicastLock: WifiManager.MulticastLock? = null
  private var webView: WebView? = null
  /** Tauri's own WebChromeClient, kept so the file picker keeps working. */
  private var chromeDelegate: WebChromeClient? = null
  private val pendingSharedFiles = mutableListOf<String>()
  private val pendingLock = Any()

  private var clipboardManager: ClipboardManager? = null
  private var clipboardListener: ClipboardManager.OnPrimaryClipChangedListener? = null

  /**
   * SHA-256 of the clip this device last wrote or pushed. Written from the
   * WebView bridge thread and read from the main thread, so it is volatile.
   */
  @Volatile private var lastClipboardHash: String? = null

  /**
   * Whether the webview has something to do on Back (close a sheet, leave a
   * non-default tab). Written from the JavaScript bridge thread, read from the
   * main thread, so it is volatile.
   */
  @Volatile private var backHandled = false

  /**
   * Staging copies (`content://` → cache) run here instead of on the WebView's
   * JavaScript bridge thread, so sharing a multi-GB video cannot freeze the UI.
   */
  private val ioExecutor: ExecutorService = Executors.newCachedThreadPool()

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    // Acquire before super.onCreate: WryActivity starts the Rust runtime from
    // onCreate, and mdns-sd needs multicast permission as soon as it boots.
    // acquireMulticastLock swallows failures so a Wi-Fi quirk cannot crash us.
    acquireMulticastLock()
    super.onCreate(savedInstanceState)
    requestCameraPermission()
    requestLegacyWritePermission()
    handleShareIntent(intent)
    registerBackHandler()
    attachClipboardWatcher()
  }

  /**
   * Hardware Back is handed to the webview when it has something to do — close
   * the pairing sheet, leave a non-default tab — and otherwise falls through to
   * the system, which leaves the app. Without this the first press quit from
   * any tab and threw away the user's place.
   */
  private fun registerBackHandler() {
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          if (!backHandled) {
            isEnabled = false
            onBackPressedDispatcher.onBackPressed()
            isEnabled = true
            return
          }
          val view = webView
          if (view == null) {
            finish()
            return
          }
          // Cleared until the webview reports its next state, so a press cannot
          // be swallowed by a stale flag if JavaScript never answers.
          backHandled = false
          view.evaluateJavascript(
            "window.dispatchEvent(new CustomEvent('opendrop-back'));",
            null,
          )
        }
      },
    )
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    setIntent(intent)
    handleShareIntent(intent)
  }

  /**
   * Android 10+ only delivers clipboard changes to the focused app. A clip
   * copied while OpenDrop was in the background therefore shows up here on the
   * next focus; [forwardClipboardText] drops values this device already sent.
   */
  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (hasFocus) forwardClipboardText(readClipboardText())
  }

  override fun onWebViewCreate(webView: WebView) {
    // Let Tauri finish configuring the view (asset loader, clients) first.
    super.onWebViewCreate(webView)
    this.webView = webView
    try {
      // Debug builds only: a release APK must never be inspectable over adb.
      val debuggable =
        (applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) != 0
      WebView.setWebContentsDebuggingEnabled(debuggable)
    } catch (err: Exception) {
      Log.w(TAG, "Could not configure WebView debugging", err)
    }
    // Do not replace webView.webViewClient: Tauri's https://tauri.localhost/
    // asset loader depends on it.
    // One instance answers under both names: `OpenDropAndroid` is the app's own
    // bridge, and `__opendropNative` is the object the TypeScript bridge also
    // merges its notification/clipboard callbacks into.
    val nativeBridge = NativeBridge()
    webView.addJavascriptInterface(nativeBridge, "OpenDropAndroid")
    webView.addJavascriptInterface(nativeBridge, "__opendropNative")
    configureMediaCapture(webView)
    // Replay notifications/clips captured while the WebView was rebuilding.
    OpenDropBridge.attach(this)
  }

  override fun onDestroy() {
    OpenDropBridge.detach(this)
    clipboardListener?.let { listener ->
      try {
        clipboardManager?.removePrimaryClipChangedListener(listener)
      } catch (err: Exception) {
        Log.w(TAG, "Could not stop watching the clipboard", err)
      }
    }
    clipboardListener = null
    clipboardManager = null
    try {
      multicastLock?.let { lock ->
        if (lock.isHeld) lock.release()
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not release multicast lock", err)
    }
    multicastLock = null
    webView = null
    chromeDelegate = null
    ioExecutor.shutdownNow()
    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    super.onDestroy()
  }

  // -------------------------------------------------------------------------
  // Wi-Fi multicast (mDNS / DNS-SD)
  // -------------------------------------------------------------------------

  private fun acquireMulticastLock() {
    try {
      val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
        ?: return
      multicastLock = wifi.createMulticastLock("opendrop_mdns").apply {
        setReferenceCounted(false)
        acquire()
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not acquire multicast lock", err)
    }
  }

  // -------------------------------------------------------------------------
  // Camera (QR pairing)
  // -------------------------------------------------------------------------

  /**
   * Lets `navigator.mediaDevices.getUserMedia({ video: true })` work inside the
   * Tauri webview. The previous WebChromeClient is wrapped rather than dropped:
   * Tauri uses it to open the system file picker for `<input type="file">`.
   */
  private fun configureMediaCapture(webView: WebView) {
    webView.settings.apply {
      javaScriptEnabled = true
      mediaPlaybackRequiresUserGesture = false
      domStorageEnabled = true
    }

    // WebView.getWebChromeClient() only exists from API 26; below that Tauri's
    // client cannot be recovered, so only the camera override is installed.
    val delegate =
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) webView.webChromeClient else null
    chromeDelegate = delegate

    webView.webChromeClient =
      object : WebChromeClient() {
        override fun onPermissionRequest(request: PermissionRequest) {
          val origin = request.origin?.host ?: ""
          val wantsVideo =
            request.resources.contains(PermissionRequest.RESOURCE_VIDEO_CAPTURE)
          if (wantsVideo && origin == "tauri.localhost") {
            runOnUiThread {
              requestCameraPermission()
              request.grant(arrayOf(PermissionRequest.RESOURCE_VIDEO_CAPTURE))
            }
          } else {
            runOnUiThread {
              val fallback = delegate
              if (fallback != null) fallback.onPermissionRequest(request) else request.deny()
            }
          }
        }

        override fun onShowFileChooser(
          view: WebView,
          filePathCallback: ValueCallback<Array<Uri>>,
          fileChooserParams: WebChromeClient.FileChooserParams,
        ): Boolean {
          val fallback = delegate ?: return false
          return fallback.onShowFileChooser(view, filePathCallback, fileChooserParams)
        }
      }
  }

  private fun isCameraGranted(): Boolean =
    ContextCompat.checkSelfPermission(this, Manifest.permission.CAMERA) ==
      PackageManager.PERMISSION_GRANTED

  private fun requestCameraPermission() {
    if (isCameraGranted()) return
    try {
      ActivityCompat.requestPermissions(
        this,
        arrayOf(Manifest.permission.CAMERA),
        CAMERA_PERMISSION_REQUEST,
      )
    } catch (err: Exception) {
      Log.w(TAG, "Could not request camera permission", err)
    }
  }

  /**
   * Android 9 and older need WRITE_EXTERNAL_STORAGE before OpenDrop can copy a
   * received file into the public Download folder. API 29+ uses MediaStore and
   * needs no runtime permission.
   */
  private fun requestLegacyWritePermission() {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) return
    val granted =
      ContextCompat.checkSelfPermission(this, Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
        PackageManager.PERMISSION_GRANTED
    if (granted) return
    try {
      ActivityCompat.requestPermissions(
        this,
        arrayOf(Manifest.permission.WRITE_EXTERNAL_STORAGE),
        LEGACY_WRITE_PERMISSION_REQUEST,
      )
    } catch (err: Exception) {
      Log.w(TAG, "Could not request legacy storage permission", err)
    }
  }

  // -------------------------------------------------------------------------
  // Clipboard & native event delivery
  // -------------------------------------------------------------------------

  private fun attachClipboardWatcher() {
    try {
      val manager = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return
      clipboardManager = manager
      val listener = ClipboardManager.OnPrimaryClipChangedListener {
        forwardClipboardText(readClipboardText())
      }
      clipboardListener = listener
      manager.addPrimaryClipChangedListener(listener)
      // Adopt the current clip: launching OpenDrop should not immediately
      // broadcast whatever was copied before the app opened.
      lastClipboardHash = readClipboardText()?.takeIf { it.isNotBlank() }?.let(::sha256)
    } catch (err: Exception) {
      Log.w(TAG, "Could not watch the clipboard", err)
    }
  }

  private fun readClipboardText(): String? {
    return try {
      val clip = clipboardManager?.primaryClip ?: return null
      if (clip.itemCount == 0) return null
      clip.getItemAt(0).coerceToText(this)?.toString()
    } catch (err: Exception) {
      Log.w(TAG, "Could not read the clipboard", err)
      null
    }
  }

  /**
   * Forward a local clipboard value to the WebView once. Both the focus read
   * and the Quick Settings trampoline land here, so the hash check is the
   * single place that stops a synced clip from being sent straight back.
   */
  internal fun forwardClipboardText(text: String?) {
    if (text.isNullOrBlank()) return
    if (text.toByteArray(Charsets.UTF_8).size > MAX_CLIPBOARD_BYTES) return

    val hash = sha256(text)
    if (hash == lastClipboardHash) return
    lastClipboardHash = hash
    deliverNativeEvent("clipboard", JSONObject.quote(text))
  }

  /**
   * Invoke a callback the TypeScript bridge installed on
   * `window.__opendropNative`. If the page has not installed it yet, the
   * payload is queued on the window for the bridge to drain on its first
   * subscription.
   */
  internal fun deliverNativeEvent(kind: String, payloadJson: String) {
    val callback = when (kind) {
      "notification" -> "onNotification"
      "clipboard" -> "onClipboardChanged"
      else -> return
    }
    val view = webView ?: return
    val script =
      "(function(){var p=" + payloadJson + ";var n=window.__opendropNative;" +
        "if(n&&typeof n." + callback + "==='function'){n." + callback + "(p);return;}" +
        "var q=window.__opendropPendingNotifications;" +
        "if(!q){q=[];window.__opendropPendingNotifications=q;}" +
        "q.push({kind:" + JSONObject.quote(kind) + ",payload:p});})();"
    view.post { view.evaluateJavascript(script, null) }
  }

  /** Tell a visible WebView to drop a notification the phone dismissed. */
  internal fun dispatchNotificationRemoved(key: String) {
    if (key.isBlank()) return
    val view = webView ?: return
    val script =
      "window.dispatchEvent(new CustomEvent('opendrop-notification-removed',{detail:" +
        JSONObject.quote(key) + "}));"
    view.post { view.evaluateJavascript(script, null) }
  }

  private fun sha256(text: String): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(text.toByteArray(Charsets.UTF_8))
    return buildString(digest.size * 2) {
      for (byte in digest) append("%02x".format(byte.toInt() and 0xff))
    }
  }

  // -------------------------------------------------------------------------
  // JavaScript bridge
  // -------------------------------------------------------------------------

  private inner class NativeBridge {
    /**
     * Copy `content://` selections into the cache and report POSIX paths.
     *
     * The copy runs on [ioExecutor] and answers through
     * `window.__opendropTransfers.resolve(id, json)` so a large share never
     * blocks the WebView's JavaScript bridge thread.
     */
    @JavascriptInterface
    fun resolveContentUrisAsync(jsonArrayOfUris: String, callbackId: String) {
      val input = try {
        JSONArray(jsonArrayOfUris)
      } catch (err: Exception) {
        Log.w(TAG, "Invalid URI list from the webview", err)
        respondToResolver(callbackId, JSONArray())
        return
      }

      ioExecutor.execute {
        val resolved = JSONArray()
        for (index in 0 until input.length()) {
          val raw = input.optString(index, "")
          if (raw.isBlank()) continue

          val uri = Uri.parse(raw)
          when {
            uri.scheme == "content" -> {
              val copied = copyToCache(uri, cacheDir, "staged_")
              if (copied != null) {
                resolved.put(copied.absolutePath)
              } else {
                Log.w(TAG, "Could not stage content URI: $raw")
              }
            }
            uri.scheme == "file" -> resolved.put(uri.path ?: raw)
            else -> resolved.put(raw)
          }
        }
        respondToResolver(callbackId, resolved)
      }
    }

    /**
     * Copy a received file (or folder tree) into the public `Download/OpenDrop`
     * folder so it appears in the Files app and Gallery, answering through
     * `window.__opendropExports.resolve(id, path)`.
     *
     * This runs on [ioExecutor]: exporting a folder writes every file, and a
     * synchronous bridge call blocked the webview's JavaScript thread for the
     * whole copy.
     */
    @JavascriptInterface
    fun exportToPublicDownloadsAsync(
      sourcePath: String,
      relativeSubdir: String,
      callbackId: String,
    ) {
      ioExecutor.execute {
        val exported =
          try {
            val source = File(sourcePath)
            val subdir = safeSubdir(relativeSubdir)
            when {
              !source.exists() -> ""
              Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q ->
                exportWithMediaStore(source, subdir)
              else -> exportToLegacyDownloads(source, subdir)
            }
          } catch (err: Exception) {
            Log.w(TAG, "Could not export $sourcePath to Downloads", err)
            ""
          }
        respondToExport(callbackId, exported)
      }
    }

    /** Tell the shell whether a hardware Back press has work to do in-app. */
    @JavascriptInterface
    fun setBackHandled(handled: Boolean) {
      backHandled = handled
    }

    /**
     * Open a received file in another app.
     *
     * OpenDrop stores received transfers in its private files directory, which
     * no external viewer can read, so this hands out the public
     * `Download/OpenDrop` MediaStore entry when the export already ran, or a
     * FileProvider URI otherwise. Returns false when nothing could be opened;
     * the webview then falls back to the regular opener path.
     */
    @JavascriptInterface
    fun openDownloadedFile(sourcePath: String): Boolean {
      if (sourcePath.isBlank()) return false
      val source = File(sourcePath)
      if (!source.exists()) return false
      val uri = readableUriFor(source) ?: return false
      return launchViewer(uri, mimeTypeFor(source.name))
    }

    /** Drain files that arrived through the Android Share Sheet. */
    @JavascriptInterface
    fun consumePendingSharedFiles(): String {
      val result = JSONArray()
      synchronized(pendingLock) {
        val iterator = pendingSharedFiles.iterator()
        while (iterator.hasNext()) {
          val path = iterator.next()
          if (File(path).exists()) result.put(path)
          iterator.remove()
        }
      }
      return result.toString()
    }

    /** Keep the screen awake while a transfer is offering or streaming. */
    @JavascriptInterface
    fun setKeepScreenOn(enabled: Boolean) {
      runOnUiThread {
        if (enabled) {
          window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
          window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
      }
    }

    /**
     * Write a clip received from a paired device and remember its digest, so
     * the focus listener does not immediately echo it back to the sender.
     */
    @JavascriptInterface
    fun writeClipboardText(text: String) {
      if (text.isEmpty()) return
      lastClipboardHash = sha256(text)
      runOnUiThread {
        try {
          val manager = clipboardManager
            ?: (getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager)
          if (manager == null) return@runOnUiThread
          clipboardManager = manager
          manager.setPrimaryClip(ClipData.newPlainText("OpenDrop", text))
        } catch (err: Exception) {
          Log.w(TAG, "Could not write the clipboard", err)
        }
      }
    }

    /** Whether OpenDrop currently holds Android Notification Access. */
    @JavascriptInterface
    fun isNotificationAccessEnabled(): Boolean {
      return try {
        NotificationManagerCompat.getEnabledListenerPackages(this@MainActivity)
          .contains(this@MainActivity.packageName)
      } catch (err: Exception) {
        Log.w(TAG, "Could not read notification access", err)
        false
      }
    }

    /**
     * Whether Android will let OpenDrop hand an APK to the package installer.
     * Before API 26 the install was always allowed outright.
     */
    @JavascriptInterface
    fun canInstallPackages(): Boolean {
      return try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          this@MainActivity.packageManager.canRequestPackageInstalls()
        } else {
          true
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not read the install-packages permission", err)
        false
      }
    }

    /** Open the per-app "install unknown apps" screen (or app settings). */
    @JavascriptInterface
    fun openInstallPermissionSettings() {
      runOnUiThread { openInstallSettings() }
    }

    private fun openInstallSettings() {
      val packageUri = Uri.parse("package:${this@MainActivity.packageName}")
      val intent =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
          Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES).apply { data = packageUri }
        } else {
          Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply { data = packageUri }
        }
      try {
        startActivity(intent)
      } catch (err: Exception) {
        Log.w(TAG, "Could not open unknown-sources settings", err)
        // OEM builds occasionally rename the per-app screen; app details is
        // the one settings page every Android version keeps.
        try {
          startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply { data = packageUri },
          )
        } catch (fallbackErr: Exception) {
          Log.w(TAG, "Could not open app settings", fallbackErr)
        }
      }
    }

    /**
     * Hand a downloaded APK to the system package installer.
     *
     * Returns an empty string when the installer was launched, otherwise a
     * user-facing message. The TypeScript layer shows that message instead of
     * a generic "could not be opened", so a provider or installer failure is
     * diagnosable from the banner.
     *
     * The APK lives in the app cache, which no installer process can read, so
     * it is shared through the app's FileProvider (`res/xml/file_paths.xml`
     * exposes the whole cache root).
     *
     * A second <provider> with the FileProvider class is not an option: the
     * platform keys providers by ComponentName, so both entries collapse into
     * one instance whose authority is whichever declaration wins, and the
     * installer then rejects the URI with "authority ... does not match".
     */
    @JavascriptInterface
    fun installApk(apkPath: String): String {
      if (apkPath.isBlank()) {
        return "The downloaded update file is missing. Tap Install again."
      }
      val apk = File(apkPath)
      if (!apk.isFile) {
        Log.w(TAG, "Downloaded APK is missing: $apkPath")
        return "The downloaded update file is missing. Tap Install to download it again."
      }

      // The JS layer checks this before downloading the APK, but the grant can
      // be revoked between that check and the tap (and some OEM builds reset it
      // during an update), so check again immediately before launching.
      if (
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
        !packageManager.canRequestPackageInstalls()
      ) {
        runOnUiThread { openInstallSettings() }
        return "Allow OpenDrop to install unknown apps: turn on \"Allow from this source\", then tap Install again."
      }

      return try {
        val uri =
          FileProvider.getUriForFile(
            this@MainActivity,
            "${this@MainActivity.packageName}.fileprovider",
            apk,
          )
        val intent =
          Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, APK_MIME_TYPE)
            // The ClipData entry is what carries the URI grant through the
            // installer's InstallStart -> InstallStaging hand-off; the data
            // URI alone loses it.
            clipData = ClipData.newRawUri("OpenDrop update", uri)
            addFlags(
              Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK,
            )
          }
        grantInstallerReadAccess(intent, uri)
        startActivity(intent)
        ""
      } catch (err: Exception) {
        Log.w(TAG, "Could not launch the package installer", err)
        "The Android package installer could not be opened: " +
          (err.message ?: err.javaClass.simpleName)
      }
    }

    /**
     * Grant the APK URI to every installer that can handle the VIEW intent.
     *
     * A grant issued through an intent flag lives only as long as the activity
     * that received it. InstallStart finishes before InstallStaging opens the
     * APK, which left the installer unable to read the provider ("not exported
     * from UID"). An explicit grant is bound to the package instead and
     * survives that hand-off. `queryIntentActivities` needs the <queries>
     * entry in AndroidManifest.xml on Android 11+; the known package names are
     * a belt-and-braces fallback for OEM installers (Samsung One UI).
     */
    private fun grantInstallerReadAccess(intent: Intent, uri: Uri) {
      val discovered =
        try {
          packageManager
            .queryIntentActivities(intent, PackageManager.MATCH_DEFAULT_ONLY)
            .map { it.activityInfo.packageName }
        } catch (err: Exception) {
          Log.w(TAG, "Could not query package installers", err)
          emptyList()
        }
      for (installerPackage in (discovered + KNOWN_INSTALLER_PACKAGES).distinct()) {
        try {
          grantUriPermission(
            installerPackage,
            uri,
            Intent.FLAG_GRANT_READ_URI_PERMISSION,
          )
        } catch (err: Exception) {
          Log.w(TAG, "Could not grant APK read access to $installerPackage", err)
        }
      }
    }

    /** Open the system Notification Access screen (or app settings fallback). */
    @JavascriptInterface
    fun openNotificationAccessSettings() {
      try {
        startActivity(Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS))
      } catch (err: Exception) {
        Log.w(TAG, "Could not open notification access settings", err)
        try {
          startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
              data = Uri.fromParts("package", this@MainActivity.packageName, null)
            },
          )
        } catch (fallbackErr: Exception) {
          Log.w(TAG, "Could not open app settings", fallbackErr)
        }
      }
    }
  }

  /** Resolve a pending `resolveContentUrisAsync` call on the JS side. */
  private fun respondToResolver(callbackId: String, paths: JSONArray) {
    val view = webView ?: return
    val script =
      "window.__opendropTransfers && window.__opendropTransfers.resolve(" +
        JSONObject.quote(callbackId) + "," + JSONObject.quote(paths.toString()) + ");"
    view.post { view.evaluateJavascript(script, null) }
  }

  /** Resolve a pending `exportToPublicDownloadsAsync` call on the JS side. */
  private fun respondToExport(callbackId: String, path: String) {
    val view = webView ?: return
    val script =
      "window.__opendropExports && window.__opendropExports.resolve(" +
        JSONObject.quote(callbackId) + "," + JSONObject.quote(path) + ");"
    view.post { view.evaluateJavascript(script, null) }
  }

  // -------------------------------------------------------------------------
  // Public Downloads export
  // -------------------------------------------------------------------------

  /** Strip traversal and absolute segments from a JS-supplied sub-path. */
  private fun safeSubdir(raw: String): String =
    raw.split('/', '\\')
      .map { it.trim() }
      .filter { it.isNotEmpty() && it != "." && it != ".." }
      .joinToString("/")

  private fun exportWithMediaStore(source: File, subdir: String): String {
    if (!source.isDirectory) return exportFileWithMediaStore(source, subdir)

    var first: String? = null
    source.walkTopDown().filter { it.isFile }.forEach { file ->
      val relative = file.relativeTo(source).path.replace(File.separatorChar, '/')
      val nested = listOf(subdir, relative.substringBeforeLast('/', ""))
        .filter { it.isNotBlank() }
        .joinToString("/")
      val exported = exportFileWithMediaStore(file, nested)
      if (first == null && exported.isNotEmpty()) first = exported
    }
    return first ?: ""
  }

  private fun exportFileWithMediaStore(file: File, subdir: String): String {
    val resolver = contentResolver
    val relativePath = listOf("Download", "OpenDrop", subdir)
      .filter { it.isNotBlank() }
      .joinToString("/") + "/"
    val values = ContentValues().apply {
      put(MediaStore.Downloads.DISPLAY_NAME, file.name)
      put(MediaStore.Downloads.MIME_TYPE, mimeTypeFor(file.name))
      put(MediaStore.Downloads.RELATIVE_PATH, relativePath)
      put(MediaStore.Downloads.IS_PENDING, 1)
    }

    val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return ""
    try {
      resolver.openOutputStream(uri)?.use { output ->
        FileInputStream(file).use { input -> input.copyTo(output) }
      } ?: run {
        resolver.delete(uri, null, null)
        return ""
      }
    } catch (err: Exception) {
      resolver.delete(uri, null, null)
      throw err
    }

    values.clear()
    values.put(MediaStore.Downloads.IS_PENDING, 0)
    resolver.update(uri, values, null, null)
    return relativePath + file.name
  }

  /**
   * A URI another app may read: the exported MediaStore download when present,
   * otherwise a FileProvider URI for the private file.
   */
  private fun readableUriFor(source: File): Uri? {
    if (!source.isDirectory && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      mediaStoreDownloadUri(source.name)?.let { return it }
    }

    return try {
      FileProvider.getUriForFile(this, "$packageName.fileprovider", source)
    } catch (err: Exception) {
      Log.w(TAG, "No shareable URI for ${source.absolutePath}", err)
      null
    }
  }

  /**
   * Look up OpenDrop's own export of `name` in the public Downloads folder.
   * Matching is limited to the Download/OpenDrop tree, so a file with the same
   * name elsewhere in Downloads can never be opened by mistake.
   */
  private fun mediaStoreDownloadUri(name: String): Uri? {
    return try {
      contentResolver
        .query(
          MediaStore.Downloads.EXTERNAL_CONTENT_URI,
          arrayOf(MediaStore.Downloads._ID),
          "${MediaStore.Downloads.DISPLAY_NAME}=? AND " +
            "${MediaStore.Downloads.RELATIVE_PATH} LIKE ?",
          arrayOf(name, "Download/OpenDrop/%"),
          null,
        )
        ?.use { cursor ->
          if (!cursor.moveToFirst()) return null
          ContentUris.withAppendedId(
            MediaStore.Downloads.EXTERNAL_CONTENT_URI,
            cursor.getLong(0),
          )
        }
    } catch (err: Exception) {
      Log.w(TAG, "Could not find $name in Downloads", err)
      null
    }
  }

  private fun launchViewer(uri: Uri, mimeType: String): Boolean {
    return try {
      val intent = Intent(Intent.ACTION_VIEW).apply {
        setDataAndType(uri, mimeType)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
      }
      startActivity(intent)
      true
    } catch (err: Exception) {
      Log.w(TAG, "No app can open $uri", err)
      false
    }
  }

  private fun exportToLegacyDownloads(source: File, subdir: String): String {
    val base = File(
      File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "OpenDrop"),
      subdir,
    )

    if (source.isDirectory) {
      if (!base.exists() && !base.mkdirs()) return ""
      source.walkTopDown().filter { it.isFile }.forEach { file ->
        val target = File(base, file.relativeTo(source).path)
        target.parentFile?.mkdirs()
        FileInputStream(file).use { input -> target.outputStream().use { input.copyTo(it) } }
        scanFile(target)
      }
      return base.absolutePath
    }

    if (!base.exists() && !base.mkdirs()) return ""
    val target = File(base, source.name)
    FileInputStream(source).use { input -> target.outputStream().use { input.copyTo(it) } }
    scanFile(target)
    return target.absolutePath
  }

  private fun scanFile(file: File) {
    try {
      MediaScannerConnection.scanFile(
        applicationContext,
        arrayOf(file.absolutePath),
        arrayOf(mimeTypeFor(file.name)),
        null,
      )
    } catch (err: Exception) {
      Log.w(TAG, "Could not scan ${file.absolutePath}", err)
    }
  }

  private fun mimeTypeFor(name: String): String {
    val extension = name.substringAfterLast('.', "").lowercase()
    if (extension.isEmpty()) return "application/octet-stream"
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension)
      ?: "application/octet-stream"
  }

  // -------------------------------------------------------------------------
  // Share Sheet
  // -------------------------------------------------------------------------

  private fun handleShareIntent(intent: Intent?) {
    val action = intent?.action ?: return
    if (action != Intent.ACTION_SEND && action != Intent.ACTION_SEND_MULTIPLE) return

    val uris = extractSharedUris(intent)
    if (uris.isNotEmpty()) copySharedUris(uris)
  }

  @Suppress("DEPRECATION")
  private fun extractSharedUris(intent: Intent): List<Uri> {
    val uris = mutableListOf<Uri>()

    when (intent.action) {
      Intent.ACTION_SEND -> {
        val stream = intent.getParcelableExtra<Parcelable>(Intent.EXTRA_STREAM)
        (stream as? Uri)?.let(uris::add)
      }
      Intent.ACTION_SEND_MULTIPLE -> {
        val streams =
          intent.getParcelableArrayListExtra<Parcelable>(Intent.EXTRA_STREAM)
        streams?.forEach { item -> (item as? Uri)?.let(uris::add) }
      }
    }

    // Some providers only populate ClipData.
    if (uris.isEmpty()) {
      intent.clipData?.let { clip ->
        for (index in 0 until clip.itemCount) {
          clip.getItemAt(index).uri?.let(uris::add)
        }
      }
    }

    return uris.distinct()
  }

  private fun copySharedUris(uris: List<Uri>) {
    Thread {
      val sharedDir = File(cacheDir, "shared_in")
      val copied = uris.mapNotNull { uri ->
        copyToCache(uri, sharedDir, "shared_")?.absolutePath
      }
      if (copied.isEmpty()) return@Thread

      synchronized(pendingLock) { pendingSharedFiles.addAll(copied) }
      dispatchShareEvent()
    }.start()
  }

  private fun dispatchShareEvent() {
    val view = webView ?: return
    view.post {
      view.evaluateJavascript(
        "window.dispatchEvent(new CustomEvent('opendrop-share-received'));",
        null,
      )
    }
  }

  // -------------------------------------------------------------------------
  // Stream → file helpers
  // -------------------------------------------------------------------------

  private fun copyToCache(uri: Uri, directory: File, prefix: String): File? {
    return try {
      if (!directory.exists() && !directory.mkdirs()) {
        Log.w(TAG, "Could not create cache directory ${directory.absolutePath}")
        return null
      }

      val displayName = queryDisplayName(uri) ?: "file_${System.currentTimeMillis()}"
      val safeName = sanitizeFileName(displayName)
      var target = File(directory, "$prefix${System.currentTimeMillis()}_$safeName")
      var duplicate = 1
      while (target.exists()) {
        target = File(directory, "$prefix${System.currentTimeMillis()}_${duplicate}_$safeName")
        duplicate += 1
      }

      contentResolver.openInputStream(uri)?.use { input ->
        target.outputStream().use { output -> input.copyTo(output) }
      } ?: return null

      target
    } catch (err: Exception) {
      Log.w(TAG, "Could not copy $uri", err)
      null
    }
  }

  private fun queryDisplayName(uri: Uri): String? {
    return try {
      contentResolver.query(
        uri,
        arrayOf(OpenableColumns.DISPLAY_NAME),
        null,
        null,
        null,
      )?.use { cursor ->
        if (cursor.moveToFirst()) {
          val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
          if (index >= 0) cursor.getString(index) else null
        } else {
          null
        }
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not read display name for $uri", err)
      null
    }
  }

  private fun sanitizeFileName(name: String): String {
    val cleaned = name
      .replace(Regex("[^A-Za-z0-9._-]"), "_")
      .trim('.', '_')
      .take(160)
    return if (cleaned.isBlank()) "file" else cleaned
  }

  private companion object {
    const val TAG = "OpenDropAndroid"
    const val CAMERA_PERMISSION_REQUEST = 4107
    const val LEGACY_WRITE_PERMISSION_REQUEST = 4108
    const val MAX_CLIPBOARD_BYTES = 64 * 1024
    const val APK_MIME_TYPE = "application/vnd.android.package-archive"

    /** Installers that may not answer `queryIntentActivities` on some OEMs. */
    val KNOWN_INSTALLER_PACKAGES =
      listOf(
        "com.android.packageinstaller",
        "com.google.android.packageinstaller",
        "com.samsung.android.packageinstaller",
      )
  }
}
