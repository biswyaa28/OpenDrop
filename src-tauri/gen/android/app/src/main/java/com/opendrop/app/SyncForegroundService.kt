package com.opendrop.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat

/**
 * Always-on foreground service that owns background sync on Android.
 *
 * While enabled it keeps the process (and therefore the Rust iroh engine)
 * alive when the activity is closed or swiped away. Its ongoing notification
 * is the user's visible privacy control: one tap can sync the clipboard now,
 * pause/resume background capture, or turn sync off completely.
 */
class SyncForegroundService : Service() {
  override fun onBind(intent: Intent?): android.os.IBinder? = null

  override fun onCreate() {
    super.onCreate()
    createChannel()
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    when (intent?.action) {
      ACTION_DISABLE, ACTION_STOP -> {
        handleDisable()
        return START_NOT_STICKY
      }
      ACTION_PAUSE -> {
        setPausedPreference(true)
        NativeSync.setPaused(true)
        promote()
        return START_STICKY
      }
      ACTION_RESUME -> {
        setPausedPreference(false)
        NativeSync.setPaused(false)
        promote()
        return START_STICKY
      }
      else -> {
        if (!prefs(this).getBoolean(KEY_ENABLED, true)) {
          // No sync feature is enabled any more; do not resurrect from a
          // sticky restart or an old PendingIntent.
          stopSelf(startId)
          return START_NOT_STICKY
        }
        promote()
        PendingSyncQueue.flush(this)
        return START_STICKY
      }
    }
  }

  /** Update the ongoing notification in place from another app component. */
  fun refreshNotification() {
    if (!running) return
    try {
      val manager = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
      manager?.notify(NOTIFICATION_ID, buildNotification())
    } catch (err: Exception) {
      Log.w(TAG, "Could not refresh the sync notification", err)
    }
  }

  override fun onDestroy() {
    running = false
    NativeSync.setServiceActive(false)
    removeNotification()
    super.onDestroy()
  }

  private fun handleDisable() {
    prefs(this).edit()
      .putBoolean(KEY_ENABLED, false)
      .putBoolean(KEY_PAUSED, false)
      .putBoolean(KEY_PENDING_DISABLE, true)
      .apply()
    NativeSync.setPaused(false)
    NativeSync.disableSync()
    running = false
    NativeSync.setServiceActive(false)
    removeNotification()
    stopSelf()
  }

  private fun setPausedPreference(paused: Boolean) {
    prefs(this).edit().putBoolean(KEY_PAUSED, paused).apply()
  }

  private fun promote() {
    val notification = buildNotification()
    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        startForeground(
          NOTIFICATION_ID,
          notification,
          ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
        )
      } else {
        startForeground(NOTIFICATION_ID, notification)
      }
      running = true
      NativeSync.setServiceActive(true)
      NativeSync.setPaused(isPaused(this))
    } catch (err: Exception) {
      Log.w(TAG, "Could not promote the sync service", err)
    }
  }

  private fun createChannel() {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    try {
      val manager = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
        ?: return
      val channel = NotificationChannel(
        CHANNEL_ID,
        "Background sync",
        NotificationManager.IMPORTANCE_LOW,
      ).apply {
        description = "Keeps clipboard and notification sync running in the background."
        setShowBadge(false)
        enableVibration(false)
        setSound(null, null)
      }
      manager.createNotificationChannel(channel)
    } catch (err: Exception) {
      Log.w(TAG, "Could not create the sync channel", err)
    }
  }

  private fun buildNotification(): Notification {
    val openApp = Intent(this, MainActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
    }
    val contentIntent = PendingIntent.getActivity(
      this,
      REQUEST_OPEN,
      openApp,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    val syncClip = Intent(this, ClipboardSyncActivity::class.java).apply {
      flags = Intent.FLAG_ACTIVITY_NEW_TASK or
        Intent.FLAG_ACTIVITY_CLEAR_TOP or
        Intent.FLAG_ACTIVITY_NO_ANIMATION
    }
    val syncClipIntent = PendingIntent.getActivity(
      this,
      REQUEST_SYNC_CLIP,
      syncClip,
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    val paused = isPaused(this)
    val pauseAction = if (paused) ACTION_RESUME else ACTION_PAUSE
    val toggleIntent = PendingIntent.getService(
      this,
      REQUEST_TOGGLE,
      Intent(this, SyncForegroundService::class.java).setAction(pauseAction),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )
    val disableIntent = PendingIntent.getService(
      this,
      REQUEST_DISABLE,
      Intent(this, SyncForegroundService::class.java).setAction(ACTION_DISABLE),
      PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    val text = if (paused) {
      "Paused · tap Resume to keep syncing"
    } else {
      "Syncing notifications and clipboard"
    }

    return NotificationCompat.Builder(this, CHANNEL_ID)
      .setSmallIcon(R.drawable.ic_stat_opendrop)
      .setContentTitle("OpenDrop sync")
      .setContentText(text)
      .setStyle(NotificationCompat.BigTextStyle().bigText(text))
      .setContentIntent(contentIntent)
      .addAction(0, "Sync clipboard", syncClipIntent)
      .addAction(0, if (paused) "Resume" else "Pause", toggleIntent)
      .addAction(0, "Turn off", disableIntent)
      .setOngoing(true)
      .setOnlyAlertOnce(true)
      .setSilent(true)
      .setPriority(NotificationCompat.PRIORITY_LOW)
      .setCategory(NotificationCompat.CATEGORY_SERVICE)
      .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
      .build()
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
      Log.w(TAG, "Could not stop the sync notification", err)
    }
    try {
      NotificationManagerCompat.from(this).cancel(NOTIFICATION_ID)
    } catch (err: Exception) {
      Log.w(TAG, "Could not clear the sync notification", err)
    }
  }

  companion object {
    private const val TAG = "OpenDropSyncService"
    const val CHANNEL_ID = "opendrop_sync"
    const val NOTIFICATION_ID = 4110
    private const val PREFS = "opendrop_sync"
    private const val KEY_ENABLED = "enabled"
    private const val KEY_PAUSED = "paused"
    private const val KEY_NOTIFICATIONS_ENABLED = "notifications_enabled"
    private const val KEY_CLIPBOARD_ENABLED = "clipboard_enabled"
    private const val KEY_PENDING_DISABLE = "pending_disable"
    private const val ACTION_START = "com.opendrop.app.SYNC_START"
    private const val ACTION_PAUSE = "com.opendrop.app.SYNC_PAUSE"
    private const val ACTION_RESUME = "com.opendrop.app.SYNC_RESUME"
    private const val ACTION_DISABLE = "com.opendrop.app.SYNC_DISABLE"
    private const val ACTION_STOP = "com.opendrop.app.SYNC_STOP"
    private const val REQUEST_OPEN = 41100
    private const val REQUEST_SYNC_CLIP = 41101
    private const val REQUEST_TOGGLE = 41102
    private const val REQUEST_DISABLE = 41103

    @Volatile
    var running: Boolean = false
      private set

    private fun prefs(context: Context) =
      context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun isPaused(context: Context): Boolean = prefs(context).getBoolean(KEY_PAUSED, false)

    /** True when notification mirroring is enabled and not paused. */
    fun isNotificationCaptureEnabled(context: Context): Boolean =
      prefs(context).getBoolean(KEY_NOTIFICATIONS_ENABLED, true) && !isPaused(context)

    /** True when clipboard sync is enabled and not paused. */
    fun isClipboardCaptureEnabled(context: Context): Boolean =
      prefs(context).getBoolean(KEY_CLIPBOARD_ENABLED, true) && !isPaused(context)

    /** Mirror the two sync switches into the service's local capture policy. */
    fun setFeaturePreferences(
      context: Context,
      notificationsEnabled: Boolean,
      clipboardEnabled: Boolean,
    ) {
      prefs(context).edit()
        .putBoolean(KEY_NOTIFICATIONS_ENABLED, notificationsEnabled)
        .putBoolean(KEY_CLIPBOARD_ENABLED, clipboardEnabled)
        .apply()
    }

    fun start(context: Context) {
      prefs(context).edit().putBoolean(KEY_ENABLED, true).apply()
      try {
        ContextCompat.startForegroundService(
          context,
          Intent(context, SyncForegroundService::class.java).setAction(ACTION_START),
        )
      } catch (err: Exception) {
        Log.w(TAG, "Could not start the sync service", err)
      }
    }

    fun stop(context: Context) {
      prefs(context).edit()
        .putBoolean(KEY_ENABLED, false)
        .putBoolean(KEY_PAUSED, false)
        .apply()
      try {
        NativeSync.setPaused(false)
      } catch (err: Exception) {
        Log.w(TAG, "Could not clear the native pause flag", err)
      }
      try {
        context.stopService(Intent(context, SyncForegroundService::class.java))
      } catch (err: Exception) {
        Log.w(TAG, "Could not stop the sync service", err)
      }
      running = false
      NativeSync.setServiceActive(false)
    }

    fun setPaused(context: Context, paused: Boolean) {
      prefs(context).edit().putBoolean(KEY_PAUSED, paused).apply()
      try {
        NativeSync.setPaused(paused)
      } catch (err: Exception) {
        Log.w(TAG, "Could not update the native pause flag", err)
      }
      val action = if (paused) ACTION_PAUSE else ACTION_RESUME
      val intent = Intent(context, SyncForegroundService::class.java).setAction(action)
      try {
        if (running) {
          context.startService(intent)
        } else if (prefs(context).getBoolean(KEY_ENABLED, true)) {
          ContextCompat.startForegroundService(context, intent)
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not update the sync service pause state", err)
      }
    }

    /** Read and clear the "Turn off" action claimed by the notification. */
    fun consumePendingDisable(context: Context): Boolean {
      val store = prefs(context)
      val pending = store.getBoolean(KEY_PENDING_DISABLE, false)
      if (pending) {
        store.edit().putBoolean(KEY_PENDING_DISABLE, false).apply()
      }
      return pending
    }
  }
}
