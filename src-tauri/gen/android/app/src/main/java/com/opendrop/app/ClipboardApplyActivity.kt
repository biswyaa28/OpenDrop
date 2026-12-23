package com.opendrop.app

import android.app.Activity
import android.content.ClipData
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
 * Focus trampoline for the "Clipboard received" notification action. Android
 * blocks background clipboard writes on Android 10+, so this invisible
 * activity briefly gains focus, consumes the queued text, writes it to the
 * clipboard, and finishes.
 */
class ClipboardApplyActivity : Activity() {
  private var handled = false
  private val handler = Handler(Looper.getMainLooper())
  private val timeout = Runnable { finishSafely() }

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    window.setDimAmount(0f)
    window.addFlags(WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE)
    setContentView(FrameLayout(this).apply { visibility = View.INVISIBLE })
    handler.postDelayed(timeout, 1500)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (!hasFocus || handled) return
    handled = true

    val text = try {
      NativeSync.takePendingClipboard()
    } catch (err: Exception) {
      Log.w(TAG, "Could not read the pending clipboard", err)
      ""
    }
    if (text.isNotBlank()) {
      try {
        val manager = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
        manager?.setPrimaryClip(ClipData.newPlainText("OpenDrop", text))
      } catch (err: Exception) {
        Log.w(TAG, "Could not write the clipboard", err)
      }
    }
    LocalClipboardNotifier.cancel(this)
    finishSafely()
  }

  override fun onDestroy() {
    handler.removeCallbacks(timeout)
    super.onDestroy()
  }

  private fun finishSafely() {
    if (!isFinishing) finish()
  }

  private companion object {
    const val TAG = "OpenDropClipboardApply"
  }
}
