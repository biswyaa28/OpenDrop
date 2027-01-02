package com.opendrop.app

import android.Manifest
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.ContentUris
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.app.PendingIntent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.net.wifi.WifiManager
import android.system.Os
import android.system.OsConstants
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.os.Parcelable
import android.os.PowerManager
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
import android.widget.Toast
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.InputStream
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.Future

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
  private val pendingSharedFiles = mutableListOf<SharedFile>()
  private val pendingLock = Any()

  /** Answers the session-based installer fallback launched by [installApk]. */
  private var installResultReceiver: BroadcastReceiver? = null

  /** One item staged from the Android Share Sheet. */
  private data class SharedFile(
    val path: String,
    val name: String,
    val size: Long,
    val mime: String,
  )

  private var clipboardManager: ClipboardManager? = null
  private var clipboardListener: ClipboardManager.OnPrimaryClipChangedListener? = null

  /**
   * SHA-256 of the clip this device last wrote or pushed. Written from the
   * WebView bridge thread and read from the main thread, so it is volatile.
   */
  @Volatile private var lastClipboardHash: String? = null

  /**
   * When [lastClipboardHash] was recorded. The guard is deliberately short:
   * a remote clip must not echo back, but copying the same text again later
   * is a genuine local change and should sync.
   */
  @Volatile private var lastClipboardHashAt: Long = 0L

  /**
   * Whether the user opted into live clipboard sync in the WebView. Written
   * from the JavaScript bridge thread and read from the clipboard listener, so
   * it is volatile. Off by default: no automatic capture until the frontend
   * restores the localStorage preference and calls setLiveClipboardSync.
   */
  @Volatile private var liveClipboardSync = false

  /**
   * Set when the notification Cancel relaunched a destroyed activity. The
   * WebView consumes it through `consumePendingTransferCancel` once its
   * transfer listener is live, so the action cannot be lost to the boot race.
   */
  private var pendingTransferCancel = false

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
    if (contentSources.isEmpty()) {
      cacheDir.listFiles()
        ?.filter { it.name.startsWith("staged_fd_") }
        ?.forEach { stale ->
          stale.listFiles()?.forEach { it.delete() }
          stale.delete()
        }
    }
    try {
      NativeSync.init(applicationContext, applicationContext.dataDir.absolutePath)
    } catch (err: Throwable) {
      Log.w(TAG, "Could not initialize the native sync bridge", err)
    }
    PendingSyncQueue.flush(this)
    requestCameraPermission()
    requestLegacyWritePermission()
    registerInstallResultReceiver()
    handleShareIntent(intent)
    registerBackHandler()
    attachClipboardWatcher()
    if (intent.getBooleanExtra(TransferForegroundService.EXTRA_CANCEL_TRANSFER, false)) {
      intent.removeExtra(TransferForegroundService.EXTRA_CANCEL_TRANSFER)
      // The WebView does not exist yet; replay this after the bridge is ready.
      pendingTransferCancel = true
    }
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
    if (intent.getBooleanExtra(TransferForegroundService.EXTRA_CANCEL_TRANSFER, false)) {
      intent.removeExtra(TransferForegroundService.EXTRA_CANCEL_TRANSFER)
      dispatchTransferCancel()
    }
  }

  /**
   * Forward the notification's Cancel action to the WebView, which owns the
   * transfer registry and can abort every active leg through `cancel_transfer`.
   */
  private fun dispatchTransferCancel() {
    pendingTransferCancel = false
    TransferForegroundService.stop(this)
    val view = webView ?: return
    view.post {
      view.evaluateJavascript(
        "window.dispatchEvent(new CustomEvent('opendrop-transfer-cancel'));",
        null,
      )
    }
  }

  /**
   * Listen for the result of a session-based install. The platform delivers
   * [PackageInstaller.STATUS_PENDING_USER_ACTION] first, carrying the
   * confirmation activity that must be launched; success/failure arrive later.
   */
  private fun registerInstallResultReceiver() {
    if (installResultReceiver != null) return
    val receiver =
      object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
          // The broadcast is not exported, but a package can still deliver an
          // intent with the same action; only act on our own result envelope.
          if (intent.action != INSTALL_RESULT_ACTION) return
          val status = intent.getIntExtra(
            PackageInstaller.EXTRA_STATUS,
            PackageInstaller.STATUS_FAILURE,
          )
          when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
              val confirmation =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                  intent.getParcelableExtra(
                    Intent.EXTRA_INTENT,
                    Intent::class.java,
                  )
                } else {
                  @Suppress("DEPRECATION")
                  intent.getParcelableExtra(Intent.EXTRA_INTENT)
                }
              if (confirmation == null) {
                Log.w(TAG, "Install confirmation intent was missing")
                notifyInstallFailure("The Android installer could not open its confirmation screen.")
                return
              }
              try {
                confirmation.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                startActivity(confirmation)
              } catch (err: Exception) {
                Log.w(TAG, "Could not launch the install confirmation", err)
                notifyInstallFailure(
                  "The Android installer could not be opened: " +
                    (err.message ?: err.javaClass.simpleName),
                )
              }
            }
            PackageInstaller.STATUS_SUCCESS -> {
              Log.i(TAG, "Package installer reported success")
            }
            else -> {
              val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
              Log.w(TAG, "Package install failed with status $status: $message")
              notifyInstallFailure(
                message?.takeIf { it.isNotBlank() }
                  ?: "The update could not be installed (status $status).",
              )
            }
          }
        }
      }
    try {
      val filter = IntentFilter(INSTALL_RESULT_ACTION)
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
      } else {
        registerReceiver(receiver, filter)
      }
      installResultReceiver = receiver
    } catch (err: Exception) {
      Log.w(TAG, "Could not register the install-result receiver", err)
    }
  }

  private fun notifyInstallFailure(message: String) {
    runOnUiThread {
      try {
        Toast.makeText(this, message, Toast.LENGTH_LONG).show()
      } catch (err: Exception) {
        Log.w(TAG, "Could not show the install failure", err)
      }
    }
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
    trackSystemInsets()
    // Replay notifications/clips captured while the WebView was rebuilding.
    OpenDropBridge.attach(this)
  }

  /**
   * Latest system-bar and cutout insets in CSS pixels (top, right, bottom,
   * left). The edge-to-edge window draws behind the status and navigation
   * bars; the page reads these through `--inset-*` so its frosted top bar and
   * floating nav can clear them even on WebViews whose
   * `env(safe-area-inset-*)` is zero.
   */
  @Volatile private var insetsCss = floatArrayOf(0f, 0f, 0f, 0f)

  private fun trackSystemInsets() {
    val content = findViewById<android.view.View>(android.R.id.content) ?: return
    ViewCompat.setOnApplyWindowInsetsListener(content) { _, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
      )
      val density = resources.displayMetrics.density
      insetsCss = floatArrayOf(
        bars.top / density,
        bars.right / density,
        bars.bottom / density,
        bars.left / density,
      )
      pushSystemInsets()
      // Not consumed: the WebView still gets its own env() values.
      insets
    }
    ViewCompat.requestApplyInsets(content)
  }

  private fun pushSystemInsets() {
    val view = webView ?: return
    val v = insetsCss
    val script =
      "(function(){var s=document.documentElement.style;" +
        "s.setProperty('--inset-top','${v[0]}px');" +
        "s.setProperty('--inset-right','${v[1]}px');" +
        "s.setProperty('--inset-bottom','${v[2]}px');" +
        "s.setProperty('--inset-left','${v[3]}px');})();"
    view.post { view.evaluateJavascript(script, null) }
  }

  override fun onResume() {
    super.onResume()
    visible = true
    PendingSyncQueue.flush(this)
    pushSystemInsets()
  }

  override fun onPause() {
    visible = false
    super.onPause()
  }

  override fun onDestroy() {
    visible = false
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
    installResultReceiver?.let { receiver ->
      try {
        unregisterReceiver(receiver)
      } catch (err: Exception) {
        Log.w(TAG, "Could not stop listening for install results", err)
      }
    }
    installResultReceiver = null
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
      lastClipboardHashAt = System.currentTimeMillis()
    } catch (err: Exception) {
      Log.w(TAG, "Could not watch the clipboard", err)
    }
  }

  private fun readClipboardText(): String? {
    return try {
      val clip = clipboardManager?.primaryClip ?: return null
      if (isSensitiveClip(clip)) return null
      if (clip.itemCount == 0) return null
      clip.getItemAt(0).coerceToText(this)?.toString()
    } catch (err: Exception) {
      Log.w(TAG, "Could not read the clipboard", err)
      null
    }
  }

  /**
   * Password managers and apps marking a clip concealed set Android's
   * sensitive flag (API 33+). Such clips must never cross the sync channel.
   */
  private fun isSensitiveClip(clip: ClipData): Boolean {
    return try {
      clip.description?.extras?.getBoolean(SENSITIVE_CLIP_EXTRA, false) == true
    } catch (err: Exception) {
      false
    }
  }

  /**
   * Forward a local clipboard value to the WebView once. Both the focus read
   * and the Quick Settings trampoline land here, so the hash check is the
   * single place that stops a synced clip from being sent straight back.
   */
  internal fun forwardClipboardText(text: String?, force: Boolean = false) {
    // Automatic captures respect the opt-in switch and the pause action. The
    // Quick Settings tile / notification action passes force=true because
    // tapping it is an explicit user action.
    if (
      !force &&
        (!liveClipboardSync || !SyncForegroundService.isClipboardCaptureEnabled(this@MainActivity))
    ) {
      return
    }
    if (text.isNullOrBlank()) return
    if (text.toByteArray(Charsets.UTF_8).size > MAX_CLIPBOARD_BYTES) return

    val hash = sha256(text)
    val now = System.currentTimeMillis()
    if (
      !force &&
        hash == lastClipboardHash &&
        now - lastClipboardHashAt < CLIPBOARD_ECHO_WINDOW_MS
    ) {
      return
    }
    lastClipboardHash = hash
    lastClipboardHashAt = now
    deliverNativeEvent(
      if (force) "clipboard-manual" else "clipboard",
      JSONObject.quote(text),
    )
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
      "clipboard-manual" -> "onClipboardManual"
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

  /** Keep notification text short enough for every OEM's collapsed view. */
  private fun normalizeServiceText(value: String?, fallback: String): String {
    val trimmed = value?.trim().orEmpty()
    if (trimmed.isEmpty()) return fallback
    return trimmed.take(MAX_SERVICE_TEXT_CHARS)
  }

  /**
   * Android 13+ requires POST_NOTIFICATIONS before a service notification is
   * visible. Ask once, on the first transfer, and never make the transfer wait
   * for the answer.
   */
  private fun requestNotificationPermissionIfNeeded() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
    val granted =
      ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) ==
        PackageManager.PERMISSION_GRANTED
    if (granted) return
    runOnUiThread {
      try {
        ActivityCompat.requestPermissions(
          this,
          arrayOf(Manifest.permission.POST_NOTIFICATIONS),
          NOTIFICATION_PERMISSION_REQUEST,
        )
      } catch (err: Exception) {
        Log.w(TAG, "Could not request notification permission", err)
      }
    }
  }

  // -------------------------------------------------------------------------
  // JavaScript bridge
  // -------------------------------------------------------------------------

  private inner class NativeBridge {
    /**
     * Match the status and navigation bar icon colour to the app theme, which
     * can differ from the system's light/dark mode (Paper is light, Graphite
     * and OLED are dark).
     */
    @JavascriptInterface
    fun setLightSystemBars(light: Boolean) {
      runOnUiThread {
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.isAppearanceLightStatusBars = light
        controller.isAppearanceLightNavigationBars = light
      }
    }

    /** Pull-side of [pushSystemInsets]: the page asks once it has booted. */
    @JavascriptInterface
    fun getSystemInsets(): String {
      val v = insetsCss
      return "${v[0]},${v[1]},${v[2]},${v[3]}"
    }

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
        // Snapshot the JSON array on this thread before handing entries to
        // workers; org.json collections are not safe for concurrent reads.
        val rawUris = Array(input.length()) { index -> input.optString(index, "") }
        // Copy independent URIs concurrently (bounded so a 100-file share does
        // not thrash the disk) while keeping the original selection order.
        val results = arrayOfNulls<String>(rawUris.size)
        val indices = rawUris.indices.filter { index -> rawUris[index].isNotBlank() }
        val workers = Executors.newFixedThreadPool(
          minOf(indices.size, COPY_CONCURRENCY).coerceAtLeast(1)
        )
        try {
          val futures = mutableListOf<Future<*>>()
          for (index in indices) {
            futures.add(workers.submit {
              val raw = rawUris[index]
              val uri = Uri.parse(raw)
              results[index] = when {
                uri.scheme == "content" -> {
                  val staged = stageContentUri(uri, cacheDir)
                  if (staged != null) {
                    staged
                  } else {
                    Log.w(TAG, "Could not stage content URI: $raw")
                    null
                  }
                }
                uri.scheme == "file" -> {
                  val path = uri.path ?: raw
                  val confined = confine(path, filesDir, cacheDir)
                  if (confined != null) {
                    confined.path
                  } else {
                    Log.w(TAG, "Rejected out-of-scope file path: $raw")
                    null
                  }
                }
                else -> raw
              }
            })
          }
          futures.forEach { future ->
            try {
              future.get()
            } catch (err: Exception) {
              Log.w(TAG, "Could not stage a selected file", err)
            }
          }
        } finally {
          workers.shutdown()
        }
        val resolved = JSONArray()
        for (path in results) {
          if (path != null) resolved.put(path)
        }
        respondToResolver(callbackId, resolved)
      }
    }

    /** Release retained picker descriptors when a staged selection is dropped. */
    @JavascriptInterface
    fun releaseContentUris(jsonArrayOfPaths: String) {
      val paths = try {
        JSONArray(jsonArrayOfPaths)
      } catch (err: Exception) {
        Log.w(TAG, "Invalid staged path list", err)
        return
      }
      for (index in 0 until paths.length()) {
        val path = paths.optString(index, "")
        val descriptor = contentSources.remove(path) ?: continue
        File(path).delete() // This is an app-owned symlink; delete only the link.
        File(path).parentFile
          ?.takeIf { it.name.startsWith("staged_fd_") }
          ?.delete()
        try {
          descriptor.close()
        } catch (err: Exception) {
          Log.w(TAG, "Could not close selected document", err)
        }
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
        val source = confine(sourcePath, filesDir, cacheDir)
        if (source == null) {
          Log.w(TAG, "Rejected export of out-of-scope path: $sourcePath")
          respondToExport(callbackId, "")
          return@execute
        }
        val exported =
          try {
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
      val source = confine(sourcePath, filesDir, cacheDir) ?: return false
      if (!source.exists()) return false
      val uri = readableUriFor(source) ?: return false
      return launchViewer(uri, mimeTypeFor(source.name))
    }

    /**
     * Drain Share Sheet deliveries.
     *
     * The queue is cleared on read: the TypeScript bridge drains it on mount,
     * on the native event, and on every return to the foreground, so an item
     * must never be delivered twice.
     */
    @JavascriptInterface
    fun consumePendingShare(): String {
      val files = JSONArray()
      synchronized(pendingLock) {
        val iterator = pendingSharedFiles.iterator()
        while (iterator.hasNext()) {
          val item = iterator.next()
          if (File(item.path).exists()) {
            files.put(
              JSONObject()
                .put("path", item.path)
                .put("name", item.name)
                .put("size", item.size)
                .put("mime", item.mime),
            )
          }
          iterator.remove()
        }
      }
      return JSONObject().put("files", files).toString()
    }

    /** Drain files that arrived through the Android Share Sheet (legacy API). */
    @JavascriptInterface
    fun consumePendingSharedFiles(): String {
      val result = JSONArray()
      synchronized(pendingLock) {
        val iterator = pendingSharedFiles.iterator()
        while (iterator.hasNext()) {
          val item = iterator.next()
          if (File(item.path).exists()) result.put(item.path)
          iterator.remove()
        }
      }
      return result.toString()
    }

    /**
     * Copy a received image or video into the public gallery so Samsung
     * Gallery, Photos and Files index it immediately. API 29+ writes through
     * MediaStore with IS_PENDING while streaming, so no storage permission is
     * ever requested. Documents, archives and APKs keep going to
     * Download/OpenDrop and are rejected here.
     */
    @JavascriptInterface
    fun saveMediaToGallery(
      filePath: String,
      mimeType: String,
      displayName: String,
    ): String {
      val source = confine(filePath, filesDir, cacheDir)
      if (source == null || !source.isFile) return "The received file is missing."

      val mime =
        mimeType.trim().ifBlank { mimeTypeFor(displayName.ifBlank { source.name }) }
      val isImage = mime.startsWith("image/")
      val isVideo = mime.startsWith("video/")
      if (!isImage && !isVideo) {
        return "Only images and videos are saved to the gallery."
      }

      val name = sanitizeFileName(displayName.ifBlank { source.name })
      return try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
          saveMediaWithMediaStore(source, name, mime, isImage)
        } else {
          saveMediaToLegacyGallery(source, name, mime, isImage)
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not save $filePath to the gallery", err)
        "The file could not be saved to the gallery: " +
          (err.message ?: err.javaClass.simpleName)
      }
    }

    private fun saveMediaWithMediaStore(
      source: File,
      name: String,
      mime: String,
      isImage: Boolean,
    ): String {
      val collection =
        if (isImage) {
          MediaStore.Images.Media.EXTERNAL_CONTENT_URI
        } else {
          MediaStore.Video.Media.EXTERNAL_CONTENT_URI
        }
      val relativePath =
        (if (isImage) Environment.DIRECTORY_PICTURES else Environment.DIRECTORY_MOVIES) +
          "/OpenDrop/"
      val resolver = this@MainActivity.contentResolver
      val values = ContentValues().apply {
        put(MediaStore.MediaColumns.DISPLAY_NAME, name)
        put(MediaStore.MediaColumns.MIME_TYPE, mime)
        put(MediaStore.MediaColumns.RELATIVE_PATH, relativePath)
        put(MediaStore.MediaColumns.IS_PENDING, 1)
      }

      val uri = resolver.insert(collection, values)
        ?: return "The gallery could not create an entry for $name."
      try {
        resolver.openOutputStream(uri)?.use { output ->
          FileInputStream(source).use { input -> input.copyTo(output, COPY_BUFFER_BYTES) }
        } ?: run {
          resolver.delete(uri, null, null)
          return "The gallery could not open $name for writing."
        }
      } catch (err: Exception) {
        resolver.delete(uri, null, null)
        throw err
      }

      // Flipping IS_PENDING back to 0 is what tells the gallery app the bytes
      // are complete and safe to index.
      values.clear()
      values.put(MediaStore.MediaColumns.IS_PENDING, 0)
      resolver.update(uri, values, null, null)
      return "ok"
    }

    private fun saveMediaToLegacyGallery(
      source: File,
      name: String,
      mime: String,
      isImage: Boolean,
    ): String {
      val base = File(
        Environment.getExternalStoragePublicDirectory(
          if (isImage) Environment.DIRECTORY_PICTURES else Environment.DIRECTORY_MOVIES,
        ),
        "OpenDrop",
      )
      if (!base.exists() && !base.mkdirs()) {
        return "The gallery folder could not be created."
      }
      val target = File(base, name)
      FileInputStream(source).use { input -> target.outputStream().use { input.copyTo(it, COPY_BUFFER_BYTES) } }
      scanFile(target)
      return "ok"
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
      lastClipboardHashAt = System.currentTimeMillis()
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

    /**
     * Toggle automatic clipboard capture. Turning it on adopts the current
     * clip as the baseline, so enabling the switch does not immediately push
     * whatever was copied before the opt-in.
     */
    @JavascriptInterface
    fun setLiveClipboardSync(enabled: Boolean) {
      if (enabled && !liveClipboardSync) {
        lastClipboardHash =
          readClipboardText()
            ?.takeIf {
              it.isNotBlank() &&
                it.toByteArray(Charsets.UTF_8).size <= MAX_CLIPBOARD_BYTES
            }
            ?.let(::sha256)
        lastClipboardHashAt = System.currentTimeMillis()
      }
      liveClipboardSync = enabled
    }

    /** Read the current clip on foreground resume without waiting for a change. */
    @JavascriptInterface
    fun syncClipboardNow() {
      runOnUiThread {
        if (
          liveClipboardSync &&
            SyncForegroundService.isClipboardCaptureEnabled(this@MainActivity)
        ) {
          forwardClipboardText(readClipboardText())
        }
      }
    }

    /** Mirror the persisted sync switches into the native service. */
    @JavascriptInterface
    fun setSyncFeaturePreferences(notificationsEnabled: Boolean, clipboardEnabled: Boolean) {
      SyncForegroundService.setFeaturePreferences(
        this@MainActivity,
        notificationsEnabled,
        clipboardEnabled,
      )
    }

    /** Retry any queued notifications/clipboard from before Rust attached. */
    @JavascriptInterface
    fun flushPendingSyncQueue() {
      runOnUiThread { PendingSyncQueue.flush(this@MainActivity) }
    }

    /** Start/refresh the always-on background sync foreground service. */
    @JavascriptInterface
    fun startSyncService() {
      runOnUiThread { SyncForegroundService.start(this@MainActivity) }
    }

    @JavascriptInterface
    fun stopSyncService() {
      SyncForegroundService.stop(this@MainActivity)
    }

    @JavascriptInterface
    fun isSyncServiceRunning(): Boolean = SyncForegroundService.running

    @JavascriptInterface
    fun isSyncPaused(): Boolean = SyncForegroundService.isPaused(this@MainActivity)

    @JavascriptInterface
    fun setSyncPaused(paused: Boolean) {
      SyncForegroundService.setPaused(this@MainActivity, paused)
    }

    /** Read and clear a "Turn off sync" issued from the ongoing notification. */
    @JavascriptInterface
    fun consumePendingSyncDisable(): Boolean =
      SyncForegroundService.consumePendingDisable(this@MainActivity)

    /** Whether Android will show OpenDrop's notifications (and FGS notice). */
    @JavascriptInterface
    fun isPostNotificationsEnabled(): Boolean {
      return try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
          ContextCompat.checkSelfPermission(
            this@MainActivity,
            Manifest.permission.POST_NOTIFICATIONS,
          ) == PackageManager.PERMISSION_GRANTED
        } else {
          NotificationManagerCompat.from(this@MainActivity).areNotificationsEnabled()
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not read notification permission", err)
        false
      }
    }

    /** Show Android's runtime notification permission dialog. */
    @JavascriptInterface
    fun requestPostNotificationsPermission() {
      runOnUiThread { requestNotificationPermissionIfNeeded() }
    }

    /** Open the system app-notification settings page. */
    @JavascriptInterface
    fun openAppNotificationSettings() {
      runOnUiThread {
        try {
          if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            startActivity(
              Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).apply {
                putExtra(Settings.EXTRA_APP_PACKAGE, this@MainActivity.packageName)
              },
            )
          } else {
            openAppDetailsSettings()
          }
        } catch (err: Exception) {
          Log.w(TAG, "Could not open notification settings", err)
          openAppDetailsSettings()
        }
      }
    }

    /** Whether OpenDrop is exempt from Android battery optimization. */
    @JavascriptInterface
    fun isIgnoringBatteryOptimizations(): Boolean {
      return try {
        val power = getSystemService(Context.POWER_SERVICE) as? PowerManager
        power?.isIgnoringBatteryOptimizations(this@MainActivity.packageName) ?: true
      } catch (err: Exception) {
        Log.w(TAG, "Could not read battery optimization state", err)
        false
      }
    }

    /** Open the system battery-optimization list so OpenDrop can be unrestricted. */
    @JavascriptInterface
    fun openBatteryOptimizationSettings() {
      runOnUiThread {
        try {
          startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))
        } catch (err: Exception) {
          Log.w(TAG, "Could not open battery optimization settings", err)
          openAppDetailsSettings()
        }
      }
    }

    /** Open this app's system details page (OEM autostart guidance fallback). */
    @JavascriptInterface
    fun openAppDetailsSettings() {
      runOnUiThread {
        try {
          startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
              data = Uri.fromParts("package", this@MainActivity.packageName, null)
            },
          )
        } catch (err: Exception) {
          Log.w(TAG, "Could not open app details settings", err)
        }
      }
    }

    /**
     * Promote the ongoing notification to a foreground service. Notification
     * permission is requested on the first transfer and denying it only hides
     * the notification; the transfer itself still proceeds.
     */
    @JavascriptInterface
    fun startTransferService(title: String, detail: String) {
      requestNotificationPermissionIfNeeded()
      TransferForegroundService.start(
        this@MainActivity,
        normalizeServiceText(title, "OpenDrop transfer"),
        normalizeServiceText(detail, "Transfer in progress"),
      )
    }

    @JavascriptInterface
    fun updateTransferService(title: String, detail: String, progress: Int) {
      TransferForegroundService.update(
        this@MainActivity,
        normalizeServiceText(title, "OpenDrop transfer"),
        normalizeServiceText(detail, "Transfer in progress"),
        progress,
      )
    }

    @JavascriptInterface
    fun stopTransferService() {
      TransferForegroundService.stop(this@MainActivity)
    }

    /**
     * True once if the notification's Cancel action relaunched a destroyed
     * activity. The WebView consumes this on boot, after its transfer registry
     * is listening: replaying the action earlier would race the React mount and
     * silently drop the cancel. A warm activity uses
     * `opendrop-transfer-cancel` instead.
     */
    @JavascriptInterface
    fun consumePendingTransferCancel(): Boolean {
      if (!pendingTransferCancel) return false
      pendingTransferCancel = false
      return true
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
      // Only the update `android_update.rs` staged in cache/updates/ is
      // installable, and only if it is really an APK.
      val apk =
        confine(apkPath, cacheDir)
          ?.takeIf { it.isFile && it.name.endsWith(".apk", ignoreCase = true) }
      if (apk == null) {
        Log.w(TAG, "Rejected install request for $apkPath")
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
        // Samsung One UI hides the installer from `queryIntentActivities` on
        // some builds even with the <queries> entry, so the VIEW intent starts
        // nothing and the user sees no installer at all.
        if (intent.resolveActivity(packageManager) == null) {
          Log.w(TAG, "No package installer resolved; using a PackageInstaller session")
          installApkWithSession(apk)
        } else {
          startActivity(intent)
          ""
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not launch the package installer; trying a session", err)
        try {
          installApkWithSession(apk)
        } catch (fallbackErr: Exception) {
          Log.w(TAG, "PackageInstaller session fallback failed", fallbackErr)
          "The Android package installer could not be opened: " +
            (fallbackErr.message ?: fallbackErr.javaClass.simpleName)
        }
      }
    }

    /**
     * Fallback for installers that never answer the VIEW intent (notably
     * Samsung One UI): stream the APK into a full-install session and let the
     * platform prompt the user.
     *
     * The status arrives asynchronously at [installResultReceiver], which
     * launches `EXTRA_INTENT` for STATUS_PENDING_USER_ACTION and surfaces the
     * failure message for any other non-success status.
     */
    private fun installApkWithSession(apk: File): String {
      val installer = this@MainActivity.packageManager.packageInstaller
      // A previous attempt killed before commit leaves a session behind, and
      // stale sessions count against the installer quota until the app is
      // force-stopped. Only this app can create sessions that `mySessions`
      // reports, so abandoning them before a new update is safe.
      try {
        installer.mySessions.forEach { stale ->
          try {
            installer.abandonSession(stale.sessionId)
          } catch (err: Exception) {
            Log.w(TAG, "Could not abandon install session ${stale.sessionId}", err)
          }
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not enumerate install sessions", err)
      }
      val params =
        PackageInstaller.SessionParams(
          PackageInstaller.SessionParams.MODE_FULL_INSTALL,
        )
      val sessionId = installer.createSession(params)
      val session = installer.openSession(sessionId)
      try {
        session.openWrite("opendrop_update", 0, apk.length()).use { output ->
          FileInputStream(apk).use { input -> input.copyTo(output) }
          // Flushing to disk before commit keeps the platform from reading a
          // half-written package after the session is sealed.
          session.fsync(output)
        }
        val resultIntent =
          Intent(INSTALL_RESULT_ACTION).setPackage(this@MainActivity.packageName)
        val flags =
          PendingIntent.FLAG_UPDATE_CURRENT or
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
              PendingIntent.FLAG_MUTABLE
            } else {
              0
            }
        val pending =
          PendingIntent.getBroadcast(
            this@MainActivity,
            sessionId,
            resultIntent,
            flags,
          )
        session.commit(pending.intentSender)
      } catch (err: Exception) {
        // Leaving an uncommitted session behind burns one of the installer's
        // few slots; drop it before surfacing the original failure.
        try {
          installer.abandonSession(sessionId)
        } catch (abandonErr: Exception) {
          Log.w(TAG, "Could not abandon failed install session $sessionId", abandonErr)
        }
        throw err
      } finally {
        session.close()
      }
      return ""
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
        FileInputStream(file).use { input -> input.copyTo(output, COPY_BUFFER_BYTES) }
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
        FileInputStream(file).use { input -> target.outputStream().use { input.copyTo(it, COPY_BUFFER_BYTES) } }
        scanFile(target)
      }
      return base.absolutePath
    }

    if (!base.exists() && !base.mkdirs()) return ""
    val target = File(base, source.name)
    FileInputStream(source).use { input -> target.outputStream().use { input.copyTo(it, COPY_BUFFER_BYTES) } }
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
    if (uris.isNotEmpty()) {
      copySharedUris(uris)
    }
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

  private data class SharedSource(
    val input: InputStream,
    val displayName: String,
    val mime: String,
  )

  private fun copySharedUris(uris: List<Uri>) {
    val sharedDir = File(cacheDir, SHARED_INBOUND_DIR)
    // The read grant attached to the incoming intent is scoped to this
    // activity. Opening every stream here, before onNewIntent returns, keeps
    // the descriptors valid while the actual copy runs on a worker thread; a
    // provider that revokes the grant when the activity pauses can no longer
    // truncate the share halfway through.
    val sources = uris.mapNotNull { uri ->
      try {
        val input = contentResolver.openInputStream(uri) ?: return@mapNotNull null
        val displayName =
          queryDisplayName(uri)?.takeIf { it.isNotBlank() }
            ?: "shared_${System.currentTimeMillis()}"
        val mime = contentResolver.getType(uri) ?: mimeTypeFor(displayName)
        SharedSource(input, displayName, mime)
      } catch (err: Exception) {
        Log.w(TAG, "Could not open shared URI $uri", err)
        null
      }
    }
    if (sources.isEmpty()) return

    Thread {
      pruneSharedInbound(sharedDir)
      val copied = arrayOfNulls<SharedFile>(sources.size)
      val workers = Executors.newFixedThreadPool(
        minOf(sources.size, COPY_CONCURRENCY).coerceAtLeast(1)
      )
      try {
        val futures = mutableListOf<Future<*>>()
        sources.forEachIndexed { index, source ->
          futures.add(workers.submit {
            source.input.use { input ->
              copyStreamToCache(input, sharedDir, "shared_", source.displayName)?.let { file ->
                copied[index] = SharedFile(
                  path = file.absolutePath,
                  name = source.displayName,
                  size = file.length(),
                  mime = source.mime,
                )
              }
            }
          })
        }
        futures.forEach { future ->
          try {
            future.get()
          } catch (err: Exception) {
            Log.w(TAG, "Could not copy a shared file", err)
          }
        }
      } finally {
        workers.shutdown()
      }
      val files = copied.filterNotNull()
      if (files.isEmpty()) return@Thread

      synchronized(pendingLock) { pendingSharedFiles.addAll(files) }
      dispatchShareEvent()
    }.start()
  }

  /**
   * Keep the inbound cache bounded: a share that was never sent should not sit
   * in the app cache forever. Anything older than 24 hours is unlinked before
   * the new copies are written.
   */
  private fun pruneSharedInbound(directory: File) {
    val cutoff = System.currentTimeMillis() - SHARED_INBOUND_MAX_AGE_MS
    try {
      directory.listFiles()?.forEach { file ->
        if (file.isFile && file.lastModified() < cutoff) {
          if (!file.delete()) {
            Log.w(TAG, "Could not prune shared inbound file ${file.absolutePath}")
          }
        }
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not prune ${directory.absolutePath}", err)
    }
  }

  private fun dispatchShareEvent() {
    val view = webView ?: return
    view.post {
      // The typed bridge listens for the first event; the second is kept for
      // shells and pages built before the payload-carrying bridge landed.
      view.evaluateJavascript(
        "window.dispatchEvent(new CustomEvent('opendrop-android-share'));" +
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
      val displayName =
        queryDisplayName(uri)?.takeIf { it.isNotBlank() }
          ?: "file_${System.currentTimeMillis()}"
      val input = contentResolver.openInputStream(uri) ?: return null
      input.use { copyStreamToCache(it, directory, prefix, displayName) }
    } catch (err: Exception) {
      Log.w(TAG, "Could not copy $uri", err)
      null
    }
  }

  /**
   * Expose seekable picker files through a tiny app-owned symlink. Rust's blob
   * store can then reference the open descriptor in place, avoiding a second
   * source-sized cache copy. Providers that return pipes still use the existing
   * streaming copy path because the blob importer needs random access.
   */
  private fun stageContentUri(uri: Uri, directory: File): String? {
    var descriptor: ParcelFileDescriptor? = null
    return try {
      descriptor = contentResolver.openFileDescriptor(uri, "r") ?: return null
      val stat = Os.fstat(descriptor.fileDescriptor)
      if (!OsConstants.S_ISREG(stat.st_mode)) {
        descriptor.close()
        descriptor = null
        return copyToCache(uri, directory, "staged_")?.absolutePath
      }

      val displayName = queryDisplayName(uri)?.takeIf { it.isNotBlank() }
        ?: "file_${System.currentTimeMillis()}"
      val linkDirectory = File(directory, "staged_fd_${java.util.UUID.randomUUID()}")
      if (!linkDirectory.mkdirs()) return null
      val link = File(linkDirectory, sanitizeFileName(displayName))
      Os.symlink("/proc/self/fd/${descriptor.fd}", link.absolutePath)
      contentSources[link.absolutePath] = descriptor
      descriptor = null
      link.absolutePath
    } catch (err: Exception) {
      Log.w(TAG, "Could not expose selected document directly: $uri", err)
      null
    } finally {
      try {
        descriptor?.close()
      } catch (_: Exception) {
        // Best effort cleanup of a descriptor not retained by contentSources.
      }
    }
  }

  private fun copyStreamToCache(
    input: InputStream,
    directory: File,
    prefix: String,
    displayName: String,
  ): File? {
    return try {
      if (!directory.exists() && !directory.mkdirs()) {
        Log.w(TAG, "Could not create cache directory ${directory.absolutePath}")
        return null
      }

      val safeName = sanitizeFileName(displayName)
      var target = File(directory, "$prefix${System.currentTimeMillis()}_$safeName")
      var duplicate = 1
      while (target.exists()) {
        target = File(directory, "$prefix${System.currentTimeMillis()}_${duplicate}_$safeName")
        duplicate += 1
      }

      target.outputStream().use { output -> input.copyTo(output, COPY_BUFFER_BYTES) }
      target
    } catch (err: Exception) {
      Log.w(TAG, "Could not write a shared file to ${directory.absolutePath}", err)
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

  /**
   * Canonicalise a path the WebView supplied and require it to sit inside one of
   * [roots]. Returns null when the path escapes, and the caller reports that as
   * a missing file instead of acting on it: a renderer-supplied string is input,
   * not a capability.
   */
  private fun confine(raw: String, vararg roots: File): File? {
    if (raw.isBlank()) return null
    val candidate =
      try {
        File(raw).canonicalFile
      } catch (err: Exception) {
        Log.w(TAG, "Could not canonicalise $raw", err)
        return null
      }
    for (root in roots) {
      val base =
        try {
          root.canonicalFile
        } catch (err: Exception) {
          continue
        }
      val prefix = base.path.trimEnd(File.separatorChar) + File.separator
      if (candidate.path == base.path || candidate.path.startsWith(prefix)) return candidate
    }
    return null
  }

  private fun sanitizeFileName(name: String): String {
    val cleaned = name
      .replace(Regex("[^A-Za-z0-9._-]"), "_")
      .trim('.', '_')
      .take(160)
    return if (cleaned.isBlank()) "file" else cleaned
  }

  companion object {
    /** Keep document grants alive while Rust reads their in-place descriptors. */
    private val contentSources = ConcurrentHashMap<String, ParcelFileDescriptor>()

    /** True while an OpenDrop activity is resumed; used to choose between the
     *  WebView path and headless Rust delivery. */
    @Volatile
    var visible: Boolean = false

    const val SENSITIVE_CLIP_EXTRA = "android.content.extra.IS_SENSITIVE"
    const val TAG = "OpenDropAndroid"
    const val CAMERA_PERMISSION_REQUEST = 4107
    const val LEGACY_WRITE_PERMISSION_REQUEST = 4108
    const val NOTIFICATION_PERMISSION_REQUEST = 4110
    // Live clipboard sync accepts up to 256 KB, matching the Rust/Kotlin echo
    // suppression budget and the WebView-side SHA-256 policy.
    const val MAX_CLIPBOARD_BYTES = 256 * 1024
    const val MAX_SERVICE_TEXT_CHARS = 120
    const val CLIPBOARD_ECHO_WINDOW_MS = 15_000L
    const val APK_MIME_TYPE = "application/vnd.android.package-archive"
    val SHARED_INBOUND_DIR = "shared_inbound"
    const val SHARED_INBOUND_MAX_AGE_MS = 24 * 60 * 60 * 1000L
    const val INSTALL_RESULT_ACTION = "com.opendrop.app.INSTALL_RESULT"
    /** Copy buffer for staging, export and gallery writes. */
    const val COPY_BUFFER_BYTES = 256 * 1024
    /** Bounded concurrency for copying independent content URIs. */
    const val COPY_CONCURRENCY = 4

    /** Installers that may not answer `queryIntentActivities` on some OEMs. */
    val KNOWN_INSTALLER_PACKAGES =
      listOf(
        "com.android.packageinstaller",
        "com.google.android.packageinstaller",
        "com.samsung.android.packageinstaller",
      )
  }
}
