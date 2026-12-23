package com.opendrop.app

import android.app.Notification
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import org.json.JSONObject

/**
 * Mirrors human-readable Android notifications into OpenDrop.
 *
 * The service only extracts a flat payload (app label, title, body) and hands
 * it to [OpenDropBridge]. Encryption, trust checks, muting and the ring buffer
 * all live in the Rust engine, so this class never talks to the network.
 */
class OpenDropNotificationService : NotificationListenerService() {
  override fun onNotificationPosted(sbn: StatusBarNotification?) {
    val posted = sbn ?: return
    try {
      if (!SyncForegroundService.isNotificationCaptureEnabled(this)) return
      if (!shouldMirror(posted)) return

      val notification = posted.notification ?: return
      val extras = notification.extras ?: return

      val title =
        extras.getCharSequence(Notification.EXTRA_TITLE)?.toString()?.trim().orEmpty()
      val text =
        (extras.getCharSequence(Notification.EXTRA_BIG_TEXT)
          ?: extras.getCharSequence(Notification.EXTRA_TEXT))
          ?.toString()
          ?.trim()
          .orEmpty()

      // A progress bar or a silent status update has no human-readable body;
      // mirroring it would just add noise to the desktop feed.
      if (title.isEmpty() && text.isEmpty()) return

      val payload = JSONObject().apply {
        put("id", posted.key ?: "${posted.packageName}:${posted.id}:${posted.postTime}")
        put("package_name", posted.packageName)
        put("app_name", appLabel(posted.packageName))
        put("title", title)
        put("text", text)
        put("timestamp", posted.postTime)
        put("dismissed", false)
      }
      OpenDropBridge.deliverNotification(this, payload.toString())
    } catch (err: Exception) {
      Log.w(TAG, "Could not mirror a notification", err)
    }
  }

  override fun onListenerConnected() {
    super.onListenerConnected()
    PendingSyncQueue.flush(this)
  }

  override fun onNotificationRemoved(sbn: StatusBarNotification?) {
    val removed = sbn ?: return
    // Removals stay local: the mirrored desktop feed is append-only, but the
    // phone's own Activity feed drops a row the user already swiped away.
    val key = removed.key ?: return
    OpenDropBridge.deliverRemoval(key)
  }

  private fun shouldMirror(sbn: StatusBarNotification): Boolean {
    // Never mirror ourselves, ongoing system/media noise, or a group summary
    // that would duplicate every child notification.
    if (sbn.packageName == packageName) return false
    if (sbn.isOngoing) return false

    val flags = sbn.notification?.flags ?: return false
    return flags and Notification.FLAG_GROUP_SUMMARY == 0
  }

  private fun appLabel(packageName: String): String {
    return try {
      val info = packageManager.getApplicationInfo(packageName, 0)
      packageManager.getApplicationLabel(info).toString()
    } catch (err: Exception) {
      packageName
    }
  }

  private companion object {
    const val TAG = "OpenDropNotifications"
  }
}
