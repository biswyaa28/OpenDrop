package com.opendrop.app

import org.json.JSONObject

/**
 * Process-wide delivery point between background components (the notification
 * listener and the Quick Settings clipboard tile) and the running WebView.
 *
 * The activity attaches once `onWebViewCreate` has a usable view and detaches
 * in `onDestroy`. Events that arrive while no WebView is attached are queued,
 * so a notification posted during a cold start is not lost.
 */
internal object OpenDropBridge {
  private const val MAX_PENDING = 100

  @Volatile private var activity: MainActivity? = null
  private val pending = ArrayDeque<PendingEvent>()
  private val lock = Any()

  private data class PendingEvent(val kind: String, val payloadJson: String)

  /** Attach the visible activity and replay anything queued while it was gone. */
  fun attach(activity: MainActivity) {
    val queued: List<PendingEvent>
    synchronized(lock) {
      this.activity = activity
      queued = pending.toList()
      pending.clear()
    }
    for (event in queued) activity.deliverNativeEvent(event.kind, event.payloadJson)
  }

  fun detach(activity: MainActivity) {
    synchronized(lock) {
      if (this.activity === activity) this.activity = null
    }
  }

  /** Mirror one notification payload as JSON to the WebView. */
  fun deliverNotification(json: String) {
    deliver("notification", json)
  }

  /**
   * Forward clipboard text captured by the Quick Settings trampoline. The tile
   * is a deliberate action, so it bypasses the live-sync opt-in while still
   * deduping against the last clip the shell saw.
   */
  fun deliverClipboard(text: String) {
    val target = synchronized(lock) { activity }
    if (target != null) {
      // Route through the activity so it can dedupe against the last remote
      // clip before the value is pushed back to the paired devices.
      target.forwardClipboardText(text, force = true)
      return
    }
    deliver("clipboard-manual", JSONObject.quote(text))
  }

  /** Tell a visible WebView to drop a notification the phone dismissed. */
  fun deliverRemoval(key: String) {
    activity?.dispatchNotificationRemoved(key)
  }

  private fun deliver(kind: String, payloadJson: String) {
    val target = synchronized(lock) {
      activity ?: run {
        pending.addLast(PendingEvent(kind, payloadJson))
        while (pending.size > MAX_PENDING) pending.removeFirst()
        null
      }
    }
    target?.deliverNativeEvent(kind, payloadJson)
  }
}
