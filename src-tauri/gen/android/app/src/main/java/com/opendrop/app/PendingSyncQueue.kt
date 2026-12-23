package com.opendrop.app

import android.content.Context
import android.util.Log
import org.json.JSONObject
import java.io.File

/**
 * Small durable fallback queue used only when the Rust engine has not attached
 * yet (for example a service restarted by the system before the activity ever
 * opened). Once Rust is available every item is handed over, acknowledged, and
 * removed. Both queues are bounded so queued clipboard/notification text
 * cannot accumulate forever.
 */
internal object PendingSyncQueue {
  private const val TAG = "OpenDropPendingQueue"
  private const val NOTIFICATION_FILE = "opendrop-pending-notifications.jsonl"
  private const val CLIPBOARD_FILE = "opendrop-pending-clipboard.json"
  private const val MAX_NOTIFICATIONS = 100
  private const val MAX_CLIPBOARD_BYTES = 256 * 1024
  private const val CLIPBOARD_TTL_MS = 24 * 60 * 60 * 1000L
  private val lock = Any()

  fun enqueueNotification(context: Context, json: String) {
    synchronized(lock) {
      try {
        val file = File(context.filesDir, NOTIFICATION_FILE)
        val lines =
          if (file.exists()) {
            file.readLines().filter { it.isNotBlank() }.takeLast(MAX_NOTIFICATIONS - 1)
          } else {
            emptyList()
          }
        file.writeText((lines + json).joinToString("\n") + "\n")
      } catch (err: Exception) {
        Log.w(TAG, "Could not persist a pending notification", err)
      }
    }
  }

  fun enqueueClipboard(context: Context, text: String) {
    if (text.isBlank() || text.toByteArray(Charsets.UTF_8).size > MAX_CLIPBOARD_BYTES) return
    synchronized(lock) {
      try {
        val payload = JSONObject().apply {
          put("text", text)
          put("timestamp", System.currentTimeMillis())
        }
        File(context.filesDir, CLIPBOARD_FILE).writeText(payload.toString())
      } catch (err: Exception) {
        Log.w(TAG, "Could not persist a pending clipboard value", err)
      }
    }
  }

  /** Hand any queued work to Rust; safe to call repeatedly. */
  fun flush(context: Context) {
    flushNotifications(context)
    flushClipboard(context)
  }

  private fun flushNotifications(context: Context) {
    val file = File(context.filesDir, NOTIFICATION_FILE)
    val lines = synchronized(lock) {
      try {
        if (file.exists()) file.readLines().filter { it.isNotBlank() } else emptyList()
      } catch (err: Exception) {
        Log.w(TAG, "Could not read pending notifications", err)
        emptyList()
      }
    }
    if (lines.isEmpty()) return

    val remaining = mutableListOf<String>()
    for (line in lines) {
      val accepted = try {
        NativeSync.deliverNotification(line)
      } catch (err: Exception) {
        Log.w(TAG, "Could not hand a pending notification to Rust", err)
        false
      }
      if (!accepted) remaining.add(line)
    }
    synchronized(lock) {
      try {
        if (remaining.isEmpty()) {
          file.delete()
        } else {
          file.writeText(remaining.joinToString("\n") + "\n")
        }
      } catch (err: Exception) {
        Log.w(TAG, "Could not update pending notifications", err)
      }
    }
  }

  private fun flushClipboard(context: Context) {
    val file = File(context.filesDir, CLIPBOARD_FILE)
    val payload = synchronized(lock) {
      try {
        if (file.exists()) file.readText() else ""
      } catch (err: Exception) {
        Log.w(TAG, "Could not read pending clipboard", err)
        ""
      }
    }
    if (payload.isBlank()) return

    val text = try {
      val json = JSONObject(payload)
      val timestamp = json.optLong("timestamp", 0L)
      if (System.currentTimeMillis() - timestamp > CLIPBOARD_TTL_MS) {
        null
      } else {
        json.optString("text", "").takeIf { it.isNotBlank() }
      }
    } catch (err: Exception) {
      null
    }

    if (text == null) {
      synchronized(lock) { file.delete() }
      return
    }

    val accepted = try {
      NativeSync.pushClipboardText(text)
    } catch (err: Exception) {
      Log.w(TAG, "Could not hand pending clipboard to Rust", err)
      false
    }
    if (accepted) {
      synchronized(lock) { file.delete() }
    }
  }
}
