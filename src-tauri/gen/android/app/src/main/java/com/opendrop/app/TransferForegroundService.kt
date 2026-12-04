package com.opendrop.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/**
 * Keeps an in-flight OpenDrop transfer alive when Samsung One UI (or any
 * aggressive OEM power manager) suspends background sockets and WebView timers.
 *
 * The service owns nothing but the ongoing notification: the Rust engine still
 * performs the transfer, and the WebView updates this notification on
 * `transfer-progress` events. Cancelling from the notification launches
 * [MainActivity] with [EXTRA_CANCEL_TRANSFER], which forwards the normal
 * `opendrop-transfer-cancel` DOM event to the WebView.
 */
class TransferForegroundService : Service() {
  /** Held while any transfer is running so the CPU is not parked mid-file. */
  private var wakeLock: PowerManager.WakeLock? = null
  /** Keeps the Wi-Fi radio in high-performance mode for the whole transfer. */
  private var wifiLock: WifiManager.WifiLock? = null

  override fun onBind(intent: Intent?): android.os.IBinder? = null

  override fun onCreate() {
    super.onCreate()
    createChannel()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_STOP -> {
        running = false
        releaseKeepAlive()
        removeNotification()
        stopSelf()
        return START_NOT_STICKY
      }
      else -> {
        val title = intent?.getStringExtra(EXTRA_TITLE)?.takeIf { it.isNotBlank() }
          ?: "OpenDrop transfer"
        val detail = intent?.getStringExtra(EXTRA_DETAIL)?.takeIf { it.isNotBlank() }
          ?: "Transfer in progress"
        val progress = intent?.getIntExtra(EXTRA_PROGRESS, 0)?.coerceIn(0, 100) ?: 0
        running = true
        acquireKeepAlive()
        startForegroundCompat(buildNotification(title, detail, progress))
        return START_NOT_STICKY
      }
    }
  }

  /**
   * Android 15+ calls this when a `dataSync`/`connectedDevice` foreground
   * service has run for its time limit. The transfer itself is owned by the
   * WebView, so dropping the notification is the safe response; without this
   * override the platform throws and the service is killed abruptly.
   */
  override fun onTimeout(startId: Int, fgsType: Int) {
    Log.w(TAG, "Foreground service timed out (type=$fgsType)")
    running = false
    releaseKeepAlive()
    removeNotification()
    stopSelf(startId)
  }

  override fun onDestroy() {
    running = false
    releaseKeepAlive()
    removeNotification()
    super.onDestroy()
  }

  private fun createChannel() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    try {
      val manager = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        ?: return
      val channel = NotificationChannel(
        CHANNEL_ID,
        "Active Transfers",
        NotificationManager.IMPORTANCE_LOW,
      ).apply {
        description = "Shows an ongoing OpenDrop transfer while the screen is locked."
        setShowBadge(false)
        enableVibration(false)
        setSound(null, null)
      }
      manager.createNotificationChannel(channel)
    } catch (err: Exception) {
      Log.w(TAG, "Could not create the transfer channel", err)
    }
  }

  private fun buildNotification(
    title: String,
    detail: String,
    progress: Int,
  ): Notification {
    val openApp = Intent(this, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val contentIntent = PendingIntent.getActivity(
      this,
      REQUEST_OPEN,
      openApp,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    val cancel = Intent(this, MainActivity::class.java).apply {
      action = ACTION_CANCEL_TRANSFER
      putExtra(EXTRA_CANCEL_TRANSFER, true)
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val cancelIntent = PendingIntent.getActivity(
      this,
      REQUEST_CANCEL,
      cancel,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    return NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(R.drawable.ic_stat_opendrop)
      .setContentTitle(title)
      .setContentText(detail)
      .setStyle(NotificationCompat.BigTextStyle().bigText(detail))
      .setContentIntent(contentIntent)
      .addAction(0, "Cancel", cancelIntent)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setSilent(true)
      .setCategory(NotificationCompat.CATEGORY_PROGRESS)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setProgress(100, progress, false)
      .build()
  }

  private fun startForegroundCompat(notification: Notification) {
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        // dataSync is the narrowest type that covers an active network file
        // transfer and matches the manifest declaration.
        startForeground(
          NOTIFICATION_ID,
          notification,
          ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
        )
      } else {
        startForeground(NOTIFICATION_ID, notification)
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not promote the transfer service", err)
      // Without a notification the service still runs; transfers are not
      // blocked just because the OS refused the foreground promotion.
    }
  }

  /**
   * Keep the CPU and Wi-Fi radio awake for the lifetime of the transfer. Both
   * locks are idempotent: updates re-enter `onStartCommand`, and acquiring an
   * already-held lock would throw.
   */
  private fun acquireKeepAlive() {
    if (wakeLock?.isHeld != true) {
      try {
        val power = getSystemService(Context.POWER_SERVICE) as? PowerManager
        wakeLock = power
          ?.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "$TAG:cpu")
          ?.apply {
            setReferenceCounted(false)
            acquire()
          }
      } catch (err: Exception) {
        Log.w(TAG, "Could not acquire the CPU wake lock", err)
      }
    }

    if (wifiLock?.isHeld != true) {
      try {
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
        @Suppress("DEPRECATION")
        wifiLock = wifi
          ?.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "$TAG:wifi")
          ?.apply {
            setReferenceCounted(false)
            acquire()
          }
      } catch (err: Exception) {
        Log.w(TAG, "Could not acquire the Wi-Fi lock", err)
      }
    }
  }

  /** Release both locks once no transfer is running (stop, timeout or destroy). */
  private fun releaseKeepAlive() {
    try {
      wakeLock?.takeIf { it.isHeld }?.release()
    } catch (err: Exception) {
      Log.w(TAG, "Could not release the CPU wake lock", err)
    } finally {
      wakeLock = null
    }
    try {
      wifiLock?.takeIf { it.isHeld }?.release()
    } catch (err: Exception) {
      Log.w(TAG, "Could not release the Wi-Fi lock", err)
    } finally {
      wifiLock = null
    }
  }

  private fun removeNotification() {
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
        stopForeground(STOP_FOREGROUND_REMOVE)
      } else {
        @Suppress("DEPRECATION")
        stopForeground(true)
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not stop the foreground notification", err)
    }
    try {
      NotificationManagerCompat.from(this).cancel(NOTIFICATION_ID)
    } catch (err: Exception) {
      Log.w(TAG, "Could not clear the transfer notification", err)
    }
  }

  companion object {
    private const val TAG = "OpenDropTransfers"
    const val CHANNEL_ID = "opendrop_transfers"
    const val NOTIFICATION_ID = 4109
    const val EXTRA_TITLE = "com.opendrop.app.TRANSFER_TITLE"
    const val EXTRA_DETAIL = "com.opendrop.app.TRANSFER_DETAIL"
    const val EXTRA_PROGRESS = "com.opendrop.app.TRANSFER_PROGRESS"
    const val EXTRA_CANCEL_TRANSFER = "com.opendrop.app.CANCEL_TRANSFER"
    const val ACTION_START = "com.opendrop.app.TRANSFER_START"
    const val ACTION_UPDATE = "com.opendrop.app.TRANSFER_UPDATE"
    const val ACTION_STOP = "com.opendrop.app.TRANSFER_STOP"
    private const val ACTION_CANCEL_TRANSFER = "com.opendrop.app.TRANSFER_CANCEL"
    private const val REQUEST_OPEN = 41090
    private const val REQUEST_CANCEL = 41091

    /** True while a foreground notification is owned by this process. */
    @Volatile
    var running: Boolean = false
      private set

    fun start(context: Context, title: String, detail: String) {
      val intent = Intent(context, TransferForegroundService::class.java).apply {
        action = ACTION_START
        putExtra(EXTRA_TITLE, title)
        putExtra(EXTRA_DETAIL, detail)
        putExtra(EXTRA_PROGRESS, 0)
      }
      try {
        ContextCompat.startForegroundService(context, intent)
      } catch (err: Exception) {
        // Android 12+ refuses a background start. The transfer itself is not
        // blocked; it simply runs without the OEM keep-alive for this leg.
        Log.w(TAG, "Could not start the transfer service", err)
      }
    }

    fun update(context: Context, title: String, detail: String, progress: Int) {
      val intent = Intent(context, TransferForegroundService::class.java).apply {
        action = ACTION_UPDATE
        putExtra(EXTRA_TITLE, title)
        putExtra(EXTRA_DETAIL, detail)
        putExtra(EXTRA_PROGRESS, progress.coerceIn(0, 100))
      }
      try {
        if (running) {
          // The service is already foreground, so a plain start is permitted
          // even when the app itself is in the background.
          context.startService(intent)
        } else {
          ContextCompat.startForegroundService(context, intent)
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not update the transfer service", err)
      }
    }

    fun stop(context: Context) {
      try {
        context.stopService(Intent(context, TransferForegroundService::class.java))
      } catch (err: Exception) {
        Log.w(TAG, "Could not stop the transfer service", err)
      }
      running = false
    }
  }
}
