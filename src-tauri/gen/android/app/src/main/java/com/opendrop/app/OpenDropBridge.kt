package com.opendrop.app

import android.content.Context
import org.json.JSONObject

/**
 * Process-wide delivery point between background components (the notification
 * listener and the Quick Settings clipboard tile) and the running WebView.
 *
 * The activity attaches once `onWebViewCreate` has a usable view and detaches
 * in `onDestroy`. When no foreground WebView is attached, events go directly
 * to the Rust engine over JNI (or the bounded durable fallback queue), so
 * background sync never depends on the WebView being alive.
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

  /** Mirror one notification payload as JSON to the WebView or Rust engine. */
  fun deliverNotification(context: Context, json: String) {
    val target = synchronized(lock) { activity }
    if (target != null && MainActivity.visible) {
      target.deliverNativeEvent("notification", json)
      return
    }
    val accepted = try {
      NativeSync.deliverNotification(json)
    } catch (err: Exception) {
      false
    }
    if (!accepted) {
      PendingSyncQueue.enqueueNotification(context, json)
    }
  }

  /**
   * Forward clipboard text captured by the Quick Settings tile or the ongoing
   * notification action. Both are deliberate pushes, so they bypass the live
   * capture gate while still deduping against the last clip the shell saw.
   */
  fun deliverClipboard(context: Context, text: String) {
    val target = synchronized(lock) { activity }
    if (target != null && MainActivity.visible) {
      // Route through the activity so it can dedupe against the last remote
      // clip before the value is pushed back to the paired devices.
      target.forwardClipboardText(text, force = true)
      return
    }
    val accepted = try {
      NativeSync.pushClipboardText(text)
    } catch (err: Exception) {
      false
    }
    if (!accepted) {
      PendingSyncQueue.enqueueClipboard(context, text)
    }
  }

  /** Tell a visible WebView to drop a notification the phone dismissed, and
   *  update the persisted feed even when no WebView is attached. */
  fun deliverRemoval(key: String) {
    activity?.takeIf { MainActivity.visible }?.dispatchNotificationRemoved(key)
    try {
      NativeSync.deliverNotificationRemoved(key)
    } catch (err: Exception) {
      // Non-fatal: the warm DOM event still removed the row.
    }
  }
}
