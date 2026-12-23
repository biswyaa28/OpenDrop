package com.opendrop.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/**
 * Local notification shown when a paired device pushes clipboard text while
 * OpenDrop is not visible. Android 10+ only lets the focused app write the
 * clipboard, so the "Copy" action opens [ClipboardApplyActivity] to apply the
 * queued text. The text itself is never included in the notification.
 */
object LocalClipboardNotifier {
  private const val TAG = "OpenDropClipboardNotify"
  private const val CHANNEL_ID = "opendrop_clipboard"
  const val NOTIFICATION_ID = 4111

  @JvmStatic
  fun showClipboardReady(context: Context) {
    try {
      if (MainActivity.visible) return
      val manager = NotificationManagerCompat.from(context)
      if (!manager.areNotificationsEnabled()) return
      createChannel(context)

      val apply = Intent(context, ClipboardApplyActivity::class.java).apply {
        flags = Intent.FLAG_ACTIVITY_NEW_TASK or
          Intent.FLAG_ACTIVITY_CLEAR_TOP or
          Intent.FLAG_ACTIVITY_NO_ANIMATION
      }
      val pending = PendingIntent.getActivity(
        context,
        REQUEST_APPLY,
        apply,
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
      )
      val notification = NotificationCompat.Builder(context, CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_stat_opendrop)
        .setContentTitle("Clipboard received")
        .setContentText("Tap Copy to put it on your clipboard")
        .setContentIntent(pending)
        .addAction(0, "Copy", pending)
        .setAutoCancel(true)
        .setOnlyAlertOnce(true)
        .setPriority(NotificationCompat.PRIORITY_DEFAULT)
        .setCategory(NotificationCompat.CATEGORY_MESSAGE)
        .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
        .build()
      manager.notify(NOTIFICATION_ID, notification)
    } catch (err: Exception) {
      Log.w(TAG, "Could not post the clipboard-ready notification", err)
    }
  }

  fun cancel(context: Context) {
    try {
      NotificationManagerCompat.from(context).cancel(NOTIFICATION_ID)
    } catch (err: Exception) {
      Log.w(TAG, "Could not clear the clipboard notification", err)
    }
  }

  private fun createChannel(context: Context) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
    val manager = context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
      ?: return
    val channel = NotificationChannel(
      CHANNEL_ID,
      "Received clipboard",
      NotificationManager.IMPORTANCE_DEFAULT,
    ).apply {
      description = "Shown when clipboard text arrives while OpenDrop is hidden."
      setShowBadge(false)
      enableVibration(false)
      setSound(null, null)
    }
    manager.createNotificationChannel(channel)
  }

  private const val REQUEST_APPLY = 41111
}
