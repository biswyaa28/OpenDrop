//! Tauri IPC surface. Every command returns `Result<T, String>` so the
//! frontend receives a readable error instead of a panic or a silent failure.
//!
//! Commands resolve the P2P engine through [`Engine`], which boots it on first
//! use. That keeps startup off the main thread and makes a failed bootstrap a
//! retryable error rather than a launch failure.

use std::sync::Arc;

use iroh::EndpointId;
use tauri::State;
use tokio::sync::{Mutex as TokioMutex, oneshot};

use crate::{
    engine::Engine,
    models::{
        AppSettings, ClipboardEntry, ConflictPolicy, DirectInfo, Identity, MeasuredPath,
        PartialCleanup, PeerDevice, PhoneNotification, PreparedStagedPath, QuickSharePeer,
        StorageInfo, TransferRecord,
    },
    p2p::{self, AppState, ClipboardSyncScope},
};

use tauri::Manager;

type CommandResult<T> = std::result::Result<T, String>;

fn display_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

async fn engine(state: &State<'_, Arc<Engine>>) -> CommandResult<Arc<AppState>> {
    state.state().await
}

#[tauri::command]
pub async fn get_identity(state: State<'_, Arc<Engine>>) -> CommandResult<Identity> {
    Ok(engine(&state).await?.identity().await)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, Arc<Engine>>) -> CommandResult<AppSettings> {
    Ok(engine(&state).await?.storage.settings().await)
}

/// Persist settings. The save and its `settings-updated` event are serialised
/// together in [`AppState::update_settings`], so simultaneous calls cannot
/// reorder each other's whole-object writes.
///
/// Toggling `quick_share_enabled` starts or stops the desktop receiver in the
/// same call, so the UI switch is also the listener switch.
#[tauri::command(rename_all = "snake_case")]
pub async fn update_settings(
    _app: tauri::AppHandle,
    state: State<'_, Arc<Engine>>,
    settings: AppSettings,
) -> CommandResult<AppSettings> {
    let current = engine(&state).await?;
    let _was_enabled = current.storage.settings().await.quick_share_enabled;
    let saved = current
        .update_settings(settings)
        .await
        .map_err(display_error)?;

    #[cfg(desktop)]
    if _was_enabled != saved.quick_share_enabled
        && let Some(manager) = _app.try_state::<Arc<crate::quickshare::QuickShareManager>>()
    {
        if saved.quick_share_enabled {
            if let Err(err) = manager.start().await {
                eprintln!("opendrop: Quick Share receiver failed to start: {err:#}");
            }
        } else {
            manager.stop().await;
        }
    }

    crate::refresh_tray_menu(&_app).await;

    Ok(saved)
}

#[tauri::command]
pub async fn get_peers(state: State<'_, Arc<Engine>>) -> CommandResult<Vec<PeerDevice>> {
    Ok(engine(&state).await?.peers().await)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pair_with_peer(
    state: State<'_, Arc<Engine>>,
    endpoint_id: String,
    addrs: Option<Vec<String>>,
    nickname: Option<String>,
) -> CommandResult<PeerDevice> {
    p2p::pair_with_peer(
        engine(&state).await?,
        endpoint_id,
        addrs.unwrap_or_default(),
        nickname,
    )
    .await
    .map_err(display_error)
}

/// Direct `ip:port` addresses of this endpoint, embedded in pairing QR codes so
/// a scan connects over the local network/hotspot without any discovery round
/// trip. Empty when no usable interface address is known yet.
#[tauri::command]
pub async fn get_local_addrs(state: State<'_, Arc<Engine>>) -> CommandResult<Vec<String>> {
    let state = engine(&state).await?;
    Ok(p2p::local_dial_addrs(&state))
}

/// Direct-connect addresses for this device: LAN and Tailscale (`100.64/10`)
/// IPv4s paired with the live TCP probe port. Copy one to another device that
/// cannot see mDNS.
#[tauri::command]
pub async fn get_direct_addresses(state: State<'_, Arc<Engine>>) -> CommandResult<DirectInfo> {
    let state = engine(&state).await?;
    Ok(crate::manual::direct_addresses(&state))
}

/// Snapshot of listeners, network addresses and peers for the Connection check
/// screen. Read-only: it reports problems instead of changing any setting.
#[tauri::command]
pub async fn get_connection_check(
    state: State<'_, Arc<Engine>>,
) -> CommandResult<crate::diagnostics::ConnectionCheckReport> {
    let state = engine(&state).await?;
    Ok(crate::diagnostics::report(&state).await)
}

/// Connect to a peer by direct address instead of multicast discovery.
///
/// `address` accepts `host:port` or a bare IPv4/Tailscale IP (the documented
/// default port is then used). The peer is added to the active discovered
/// state with `source: "manual"` and remembered for the next launch.
#[tauri::command(rename_all = "snake_case")]
pub async fn connect_manual_peer(
    state: State<'_, Arc<Engine>>,
    address: String,
) -> CommandResult<PeerDevice> {
    crate::manual::connect_manual_peer(engine(&state).await?, address)
        .await
        .map_err(display_error)
}

/// Answer an inbound pairing request. Approval is the only path that persists
/// the peer; a decline sends `PairAck { accepted: false }` back to the sender.
#[tauri::command(rename_all = "snake_case")]
pub async fn respond_to_pair_request(
    state: State<'_, Arc<Engine>>,
    request_id: String,
    approve: bool,
) -> CommandResult<()> {
    engine(&state)
        .await?
        .resolve_pair_request(&request_id, approve)
        .map_err(display_error)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_paired_peer(
    state: State<'_, Arc<Engine>>,
    endpoint_id: String,
) -> CommandResult<bool> {
    let state = engine(&state).await?;
    let removed = state
        .storage
        .remove_paired_peer(&endpoint_id)
        .await
        .map_err(display_error)?;
    if removed {
        crate::manual::forget_peer(&state, &endpoint_id).await;
        state.broadcast_peers().await;
    }
    Ok(removed)
}

/// Import the selection into the blob store and offer it to a peer.
///
/// Returns immediately with a transfer id; preparation/transfer progress is
/// delivered on the `transfer-progress` event channel.
#[tauri::command(rename_all = "snake_case")]
pub async fn send_paths(
    state: State<'_, Arc<Engine>>,
    paths: Vec<String>,
    peer_id: String,
) -> CommandResult<String> {
    if paths.is_empty() {
        return Err("select at least one file or folder".into());
    }

    let state = engine(&state).await?;
    let remote: EndpointId = peer_id
        .trim()
        .parse()
        .map_err(|_| "invalid peer endpoint id".to_string())?;
    if remote == state.endpoint_id() {
        return Err("cannot send files to this same device".into());
    }

    let transfer_id = p2p::new_transfer_id();
    let task_state = state.clone();
    let task_transfer_id = transfer_id.clone();
    let staged_paths = paths.clone();
    // The registry entry has to exist before the task can touch it, otherwise an
    // instant cancel lands on nothing and `update_transfer_details` is lost. The
    // task parks on this gate until the entry is visible, and never starts at all
    // when the transfer was cancelled in that window.
    let control: p2p::ControlStream = Arc::new(TokioMutex::new(None));
    let task_control = control.clone();
    let (start_tx, start_rx) = oneshot::channel::<()>();

    let peer_name = state
        .peers()
        .await
        .into_iter()
        .find(|peer| peer.endpoint_id == peer_id.trim())
        .map(|peer| peer.name)
        .unwrap_or_else(|| {
            let head: String = peer_id.trim().chars().take(8).collect();
            format!("Device {head}")
        });

    // Retain the staged copies for as long as this send runs: fanning one
    // selection out to several peers reads the same cache files, and only the
    // last transfer to finish is allowed to delete them.
    p2p::retain_staged_paths(&state, &paths);

    let task = tokio::spawn(async move {
        if start_rx.await.is_err() {
            // Cancelled (and already reported) before it ever started.
            task_state.finish_transfer(&task_transfer_id);
            return;
        }
        if let Err(err) = p2p::send_transfer(
            task_state.clone(),
            remote,
            paths,
            task_transfer_id.clone(),
            task_control,
        )
        .await
        {
            eprintln!("opendrop: transfer {task_transfer_id} failed: {err:#}");
        }
        task_state.finish_transfer(&task_transfer_id);
    });

    // Hand the UI a cancellable handle before the first byte moves.
    state.register_transfer(
        transfer_id.clone(),
        p2p::ActiveTransfer::send(task.abort_handle(), peer_name, staged_paths, control),
    );
    // Release the task only now that its registry entry is visible.
    let _ = start_tx.send(());

    Ok(transfer_id)
}

/// Push a clipboard value captured by the Android focus/tile bridge to every
/// paired device. The engine records the digest first, so the local watcher
/// cannot echo the same text straight back.
#[tauri::command(rename_all = "snake_case")]
pub async fn push_clipboard_text(
    state: State<'_, Arc<Engine>>,
    text: String,
) -> CommandResult<usize> {
    let state = engine(&state).await?;
    p2p::push_clipboard_text(&state, text)
        .await
        .map_err(display_error)
}

/// Mirror the frontend's opt-in live clipboard preference into the engine.
///
/// The choice is persisted in `localStorage`, not `settings.json`, so it is
/// restored on the next launch and pushed back here before the watcher starts
/// acting on it. `scope` is `"paired"` (default) or `"all"`.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_live_clipboard_sync(
    state: State<'_, Arc<Engine>>,
    enabled: bool,
    scope: String,
) -> CommandResult<bool> {
    let state = engine(&state).await?;
    state.set_live_clipboard(enabled, ClipboardSyncScope::parse(&scope));
    Ok(enabled)
}

/// Tell the desktop watcher whether this app is foregrounded. Android drives
/// its own polling from the WebView visibility bridge instead.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_clipboard_watcher_active(
    state: State<'_, Arc<Engine>>,
    active: bool,
) -> CommandResult<bool> {
    let state = engine(&state).await?;
    state.set_clipboard_active(active);
    Ok(active)
}

/// Recent clipboard values synced in either direction, newest first.
///
/// The log is memory-only and bounded; it disappears when the engine stops.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_clipboard_history(
    state: State<'_, Arc<Engine>>,
) -> CommandResult<Vec<ClipboardEntry>> {
    let state = engine(&state).await?;
    Ok(state.clipboard_entries())
}

/// Forget every remembered clip and delete the persisted log, if any.
#[tauri::command(rename_all = "snake_case")]
pub async fn clear_clipboard_history(state: State<'_, Arc<Engine>>) -> CommandResult<()> {
    let state = engine(&state).await?;
    state.clear_clipboard().await.map_err(display_error)
}

/// Push one notification from Android's `NotificationListenerService` to every
/// paired device. Respects the notification-sync and per-app mute settings.
#[tauri::command(rename_all = "snake_case")]
pub async fn push_phone_notification(
    state: State<'_, Arc<Engine>>,
    notification: PhoneNotification,
) -> CommandResult<usize> {
    let state = engine(&state).await?;
    p2p::push_phone_notification(&state, notification)
        .await
        .map_err(display_error)
}

/// Newest-first snapshot of the mirrored notification feed.
#[tauri::command]
pub async fn get_phone_notifications(
    state: State<'_, Arc<Engine>>,
) -> CommandResult<Vec<PhoneNotification>> {
    Ok(engine(&state).await?.phone_notifications())
}

#[tauri::command]
pub async fn clear_phone_notifications(state: State<'_, Arc<Engine>>) -> CommandResult<()> {
    engine(&state)
        .await?
        .clear_phone_notifications()
        .await
        .map_err(display_error)
}

/// Inbound clipboard text queued on Android while the WebView was not focused.
/// Returns newest first and clears the bounded queue.
#[tauri::command]
pub async fn take_pending_android_clipboard(
    state: State<'_, Arc<Engine>>,
) -> CommandResult<Vec<String>> {
    Ok(engine(&state).await?.take_pending_android_clipboard())
}

/// Acknowledge that a live `remote-clipboard-sync` event was applied so the
/// matching queued copy is not applied a second time on the next focus.
#[tauri::command(rename_all = "snake_case")]
pub async fn ack_pending_android_clipboard(
    state: State<'_, Arc<Engine>>,
    text: String,
) -> CommandResult<()> {
    engine(&state).await?.ack_pending_android_clipboard(&text);
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_launch_at_login(app: tauri::AppHandle, enabled: bool) -> CommandResult<String> {
    crate::set_launch_at_login(enabled)?;
    crate::refresh_tray_menu(&app).await;
    Ok(crate::launch_at_login_status())
}

/// Current macOS "Launch at Login" state for the background-sync checklist.
#[tauri::command]
pub fn get_launch_at_login_status() -> CommandResult<String> {
    Ok(crate::launch_at_login_status())
}

/// Open System Settings on the Login Items screen (macOS approval step).
#[tauri::command]
pub fn open_login_items_settings() -> CommandResult<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
            .spawn()
            .map_err(display_error)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Login Items settings are only available on macOS".into())
    }
}

/// Abort an in-flight send or receive. The task is dropped, Android staging
/// copies are removed, and the transfer is recorded as cancelled.
#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_transfer(
    state: State<'_, Arc<Engine>>,
    transfer_id: String,
) -> CommandResult<()> {
    engine(&state)
        .await?
        .cancel_transfer(&transfer_id)
        .await
        .map_err(display_error)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn respond_to_offer(
    _app: tauri::AppHandle,
    state: State<'_, Arc<Engine>>,
    transfer_id: String,
    accept: bool,
    conflict_policy: Option<ConflictPolicy>,
) -> CommandResult<()> {
    let conflict_policy = conflict_policy.unwrap_or_default();
    // A Quick Share offer is owned by the receiver, not the P2P engine; the ids
    // are opaque, so ask the receiver first and fall through when it says no.
    #[cfg(desktop)]
    if let Some(manager) = _app.try_state::<Arc<crate::quickshare::QuickShareManager>>()
        && manager.resolve_offer(&transfer_id, accept, conflict_policy)
    {
        return Ok(());
    }
    engine(&state)
        .await?
        .resolve_offer(&transfer_id, accept, conflict_policy)
        .map_err(display_error)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn decline_offer(
    _app: tauri::AppHandle,
    state: State<'_, Arc<Engine>>,
    transfer_id: String,
) -> CommandResult<()> {
    #[cfg(desktop)]
    if let Some(manager) = _app.try_state::<Arc<crate::quickshare::QuickShareManager>>()
        && manager.resolve_offer(&transfer_id, false, ConflictPolicy::Keep)
    {
        return Ok(());
    }
    engine(&state)
        .await?
        .resolve_offer(&transfer_id, false, ConflictPolicy::Keep)
        .map_err(display_error)
}

/// Disk usage for the download folder plus leftover partial transfer files.
#[tauri::command]
pub async fn get_storage_info(state: State<'_, Arc<Engine>>) -> CommandResult<StorageInfo> {
    engine(&state)
        .await?
        .storage_info()
        .await
        .map_err(display_error)
}

/// Remove leftover `.part` / `.meta` artifacts without touching active
/// transfers.
#[tauri::command]
pub async fn cleanup_partial_files(state: State<'_, Arc<Engine>>) -> CommandResult<PartialCleanup> {
    engine(&state)
        .await?
        .cleanup_partials()
        .await
        .map_err(display_error)
}

/// Latest transfer history, newest first (capped at 50 entries).
#[tauri::command]
pub async fn get_transfer_history(
    state: State<'_, Arc<Engine>>,
) -> CommandResult<Vec<TransferRecord>> {
    Ok(engine(&state).await?.storage.transfer_history().await)
}

#[tauri::command]
pub async fn clear_transfer_history(state: State<'_, Arc<Engine>>) -> CommandResult<()> {
    engine(&state)
        .await?
        .storage
        .clear_transfer_history()
        .await
        .map_err(display_error)
}

/// Delete Android cache copies for staged items the user removed or cleared.
/// Only app-cache `staged_*` / `shared_in/` files can ever be affected.
#[tauri::command(rename_all = "snake_case")]
pub async fn cleanup_staged_paths(
    state: State<'_, Arc<Engine>>,
    paths: Vec<String>,
) -> CommandResult<()> {
    let state = engine(&state).await?;
    p2p::cleanup_staged_paths(&state, &paths);
    Ok(())
}

/// Pack folders into temporary archives and pass regular files through.
///
/// The archive lives in the app cache directory so it is writable on Android
/// too. The returned `is_temp_archive` flag tells the UI which items have to be
/// cleaned up after they leave the staging tray or finish transferring.
#[tauri::command(rename_all = "snake_case")]
pub async fn prepare_staged_paths(
    app: tauri::AppHandle,
    paths: Vec<String>,
) -> CommandResult<Vec<PreparedStagedPath>> {
    let base = app
        .path()
        .app_cache_dir()
        .map_err(display_error)?
        .join("staged_archives");
    tauri::async_runtime::spawn_blocking(move || crate::staging::prepare(paths, &base))
        .await
        .map_err(|err| format!("staging task failed: {err}"))?
        .map_err(display_error)
}

/// Import staging files in the background so a later send finds warm blobs in
/// the hash cache instead of hashing the whole selection after the user clicks
/// Send.
#[tauri::command(rename_all = "snake_case")]
pub async fn prewarm_paths(
    state: State<'_, Arc<Engine>>,
    paths: Vec<String>,
) -> CommandResult<usize> {
    if paths.is_empty() {
        return Ok(0);
    }
    let state = engine(&state).await?;
    p2p::prewarm_paths(&state, &paths)
        .await
        .map_err(display_error)
}

/// Measure a staging selection without walking it from the WebView. Folder
/// sizes are summed in a blocking thread and capped so a huge tree cannot
/// stall staging; the authoritative file walk still happens in `send_paths`.
#[tauri::command(rename_all = "snake_case")]
pub async fn measure_paths(paths: Vec<String>) -> CommandResult<Vec<MeasuredPath>> {
    tauri::async_runtime::spawn_blocking(move || crate::staging::measure(paths))
        .await
        .map_err(|err| format!("measure task failed: {err}"))
}

/// Quick Share neighbours currently visible over mDNS. Empty on mobile, where
/// the Quick Share stack is not compiled.
#[tauri::command]
pub async fn get_quickshare_peers(_app: tauri::AppHandle) -> CommandResult<Vec<QuickSharePeer>> {
    #[cfg(desktop)]
    if let Some(manager) = _app.try_state::<Arc<crate::quickshare::QuickShareManager>>() {
        return Ok(manager.peers());
    }
    Ok(Vec::new())
}

/// Send files (and optionally text) to a discovered Android Quick Share
/// device. Unlike `send_paths`, the target is not an iroh endpoint.
#[tauri::command(rename_all = "snake_case")]
pub async fn send_to_quickshare(
    _app: tauri::AppHandle,
    peer_id: String,
    paths: Vec<String>,
    text: Option<String>,
) -> CommandResult<String> {
    #[cfg(desktop)]
    {
        let manager = _app
            .try_state::<Arc<crate::quickshare::QuickShareManager>>()
            .ok_or_else(|| "Quick Share is not available on this device".to_string())?;
        return manager
            .send_to_quickshare(&peer_id, paths, text)
            .await
            .map_err(display_error);
    }
    #[cfg(not(desktop))]
    {
        let _ = (peer_id, paths, text);
        Err("Quick Share sending is only available on desktop".into())
    }
}
