package com.opendrop.app

import android.app.PendingIntent
import android.content.Intent
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log

/**
 * "Sync Clipboard" Quick Settings tile.
 *
 * Tapping it launches [ClipboardSyncActivity], which reads the clipboard with
 * the window focus Android 10+ requires and forwards the text to the WebView.
 */
class OpenDropClipboardTileService : TileService() {
  override fun onStartListening() {
    super.onStartListening()
    qsTile?.apply {
      state = Tile.STATE_INACTIVE
      label = "Sync Clipboard"
      updateTile()
    }
  }

  override fun onClick() {
    super.onClick()

    val intent = Intent(this, ClipboardSyncActivity::class.java).apply {
      addFlags(
        Intent.FLAG_ACTIVITY_NEW_TASK or
          Intent.FLAG_ACTIVITY_CLEAR_TOP or
          Intent.FLAG_ACTIVITY_NO_ANIMATION,
      )
    }

    try {
      if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        val pending = PendingIntent.getActivity(
          this,
          0,
          intent,
          PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        startActivityAndCollapse(pending)
      } else {
        @Suppress("DEPRECATION")
        startActivityAndCollapse(intent)
      }

      qsTile?.apply {
        state = Tile.STATE_ACTIVE
        updateTile()
      }
    } catch (err: Exception) {
      Log.w(TAG, "Could not start clipboard sync", err)
    }
  }

  private companion object {
    const val TAG = "OpenDropClipboardTile"
  }
}
