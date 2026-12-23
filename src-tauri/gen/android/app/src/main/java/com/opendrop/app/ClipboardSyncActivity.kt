package com.opendrop.app

import android.app.Activity
import android.content.ClipboardManager
import android.content.Context
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.View
import android.view.WindowManager
import android.widget.FrameLayout

/**
 * Invisible focus trampoline for the Quick Settings tile.
 *
 * Android 10+ only lets the focused app read the clipboard, and a TileService
 * never gains window focus. Tapping the tile launches this transparent
 * activity for a single frame; it reads the primary clip, hands it to
 * [OpenDropBridge], and finishes without showing UI.
 */
class ClipboardSyncActivity : Activity() {
  private var handled = false
  private val handler = Handler(Looper.getMainLooper())
  private val timeout = Runnable { finishSafely() }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    window.setDimAmount(0f)
    window.addFlags(WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE)
    setContentView(FrameLayout(this).apply { visibility = View.INVISIBLE })
    // If the system never grants focus, do not leave an invisible activity
    // sitting in the task stack.
    handler.postDelayed(timeout, 1500)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (!hasFocus || handled) return
    handled = true

    val text = readClipboardText()
    if (!text.isNullOrBlank()) OpenDropBridge.deliverClipboard(this, text)
    finishSafely()
  }

  override fun onDestroy() {
    handler.removeCallbacks(timeout)
    super.onDestroy()
  }

  private fun readClipboardText(): String? {
    return try {
      val manager = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
      val clip = manager?.primaryClip ?: return null
      if (clip.description?.extras?.getBoolean(SENSITIVE_CLIP_EXTRA, false) == true) {
        return null
      }
      if (clip.itemCount == 0) return null
      clip.getItemAt(0).coerceToText(this)?.toString()
    } catch (err: Exception) {
      Log.w(TAG, "Could not read the clipboard", err)
      null
    }
  }

  private fun finishSafely() {
    if (!isFinishing) finish()
  }

  private companion object {
    const val TAG = "OpenDropClipboard"
    const val SENSITIVE_CLIP_EXTRA = "android.content.extra.IS_SENSITIVE"
  }
}
