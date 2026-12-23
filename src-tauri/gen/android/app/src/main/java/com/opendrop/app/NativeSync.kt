package com.opendrop.app

import android.content.Context

/**
 * JNI entry points into the Rust engine for background Android components.
 *
 * The WebView normally forwards notification/clipboard events through the
 * TypeScript bridge. These methods let the notification listener, clipboard
 * trampoline and foreground service deliver work directly when no WebView is
 * attached, or when the activity was destroyed while sync keeps running.
 */
object NativeSync {
  init {
    System.loadLibrary("opendrop_lib")
  }

  @JvmStatic external fun init(context: Context, dataDir: String)

  @JvmStatic external fun deliverNotification(json: String): Boolean

  @JvmStatic external fun deliverNotificationRemoved(key: String)

  @JvmStatic external fun pushClipboardText(text: String): Boolean

  @JvmStatic external fun setServiceActive(active: Boolean)

  @JvmStatic external fun setPaused(paused: Boolean)

  @JvmStatic external fun disableSync()

  @JvmStatic external fun takePendingClipboard(): String
}
