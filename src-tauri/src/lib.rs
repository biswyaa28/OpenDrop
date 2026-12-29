#[cfg(target_os = "android")]
mod android_bridge;
mod commands;
mod diagnostics;
mod discovery;
mod engine;
mod fast_export;
mod file_names;
mod hash_cache;
mod manual;
mod models;
mod p2p;
#[cfg(desktop)]
mod quickshare;
mod resume;
mod staging;
mod storage;
pub mod transport;

#[cfg(target_os = "android")]
mod android_update;

use engine::Engine;
use std::sync::Arc;
use tauri::Manager;

/// How long macOS needs to finish its animated fullscreen transition before the
/// window can be hidden or the process can exit. Hiding or quitting mid-flight
/// is what strands a fullscreen Space on screen with nothing painting into it.
#[cfg(target_os = "macos")]
const FULLSCREEN_SETTLE: std::time::Duration = std::time::Duration::from_millis(800);

/// Exit handshake state for the fullscreen quit path:
/// `0` idle, `1` leaving fullscreen (exit held), `2` released to quit.
#[cfg(target_os = "macos")]
static EXIT_HANDSHAKE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Tray id, shared with the progress publisher that writes the menu-bar title.
/// Desktop-only because mobile targets have no tray to address.
#[cfg(desktop)]
pub(crate) const TRAY_ID: &str = "opendrop";

#[cfg(desktop)]
const NEARBY_MENU_LIMIT: usize = 10;
#[cfg(desktop)]
const RECENT_MENU_LIMIT: usize = 5;

/// Last menu snapshot written to the tray, so the periodic refresh does not
/// rebuild an identical menu (which would disturb one that is open).
#[cfg(desktop)]
static TRAY_MENU_SIGNATURE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// "Launch at Login" backed by `SMAppService` (macOS 13+). Raw Objective-C
/// calls keep this dependency-free; non-macOS builds omit the item entirely.
#[cfg(target_os = "macos")]
mod login_item {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject, Bool as ObjcBool};
    use objc2_foundation::{NSError, NSString};

    // Linking the framework registers SMAppService with the ObjC runtime so
    // `AnyClass::get` can find it at launch.
    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}

    fn main_app_service() -> Option<*mut AnyObject> {
        let cls = AnyClass::get(c"SMAppService")?;
        let service: *mut AnyObject = unsafe { msg_send![cls, mainAppService] };
        (!service.is_null()).then_some(service)
    }

    /// `Some(true)` when the app is registered as a login item, `Some(false)`
    /// for any other SMAppService status, `None` when the class is missing.
    pub fn is_enabled() -> Option<bool> {
        let status = status();
        if status == "unavailable" {
            None
        } else {
            Some(status == "enabled")
        }
    }

    /// Machine-readable state for the onboarding checklist: `enabled`,
    /// `not_registered`, `requires_approval`, `not_found` or `unavailable`.
    pub fn status() -> &'static str {
        let Some(service) = main_app_service() else {
            return "unavailable";
        };
        // 0 = notRegistered, 1 = enabled, 2 = requiresApproval, 3 = notFound.
        let status: isize = unsafe { msg_send![service, status] };
        match status {
            0 => "not_registered",
            1 => "enabled",
            2 => "requires_approval",
            3 => "not_found",
            _ => "unknown",
        }
    }

    pub fn set_enabled(enabled: bool) -> Result<(), String> {
        let service =
            main_app_service().ok_or_else(|| "SMAppService is unavailable".to_string())?;
        let mut error: *mut NSError = std::ptr::null_mut();
        let ok: ObjcBool = unsafe {
            if enabled {
                msg_send![service, registerAndReturnError: &mut error as *mut *mut NSError]
            } else {
                msg_send![service, unregisterAndReturnError: &mut error as *mut *mut NSError]
            }
        };
        if ok.as_bool() {
            return Ok(());
        }
        if error.is_null() {
            return Err("SMAppService request failed without details".to_string());
        }
        let description: *mut NSString = unsafe { msg_send![error, localizedDescription] };
        if description.is_null() {
            Err("SMAppService request failed".to_string())
        } else {
            Err(unsafe { (*description).to_string() })
        }
    }
}

/// App Nap would otherwise throttle timers and network work shortly after the
/// window is hidden to the tray, which is exactly when discovery, presence
/// probes and background sync must keep running. Hold a user-initiated
/// activity (still allowing idle system sleep) while the engine is alive.
#[cfg(target_os = "macos")]
mod app_nap {
    use std::sync::Mutex;

    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;

    static ACTIVITY: Mutex<Option<usize>> = Mutex::new(None);
    // NSActivityUserInitiatedAllowingIdleSystemSleep.
    const OPTIONS: u64 = 0x00EF_FFFF;

    pub fn set_prevented(enabled: bool) {
        let Ok(mut guard) = ACTIVITY.lock() else {
            return;
        };
        if enabled {
            if guard.is_some() {
                return;
            }
            unsafe {
                let Some(cls) = AnyClass::get(c"NSProcessInfo") else {
                    return;
                };
                let info: *mut AnyObject = msg_send![cls, processInfo];
                if info.is_null() {
                    return;
                }
                let reason = NSString::from_str("OpenDrop background activity");
                let token: *mut AnyObject = msg_send![
                    info,
                    beginActivityWithOptions: OPTIONS,
                    reason: &*reason
                ];
                if token.is_null() {
                    return;
                }
                let token: *mut AnyObject = msg_send![token, retain];
                *guard = Some(token as usize);
            }
        } else if let Some(token) = guard.take() {
            unsafe {
                let Some(cls) = AnyClass::get(c"NSProcessInfo") else {
                    return;
                };
                let info: *mut AnyObject = msg_send![cls, processInfo];
                if info.is_null() {
                    return;
                }
                let token = token as *mut AnyObject;
                let _: () = msg_send![info, endActivity: token];
                let _: () = msg_send![token, release];
            }
        }
    }
}

/// Keep the process out of App Nap while the P2P engine runs.
/// A no-op off macOS.
pub(crate) fn set_engine_active(active: bool) {
    #[cfg(target_os = "macos")]
    app_nap::set_prevented(active);
    #[cfg(not(target_os = "macos"))]
    let _ = active;
}

/// Current Launch at Login state, or `"unavailable"` off macOS.
pub(crate) fn launch_at_login_status() -> String {
    #[cfg(target_os = "macos")]
    {
        login_item::status().to_string()
    }
    #[cfg(not(target_os = "macos"))]
    {
        "unavailable".to_string()
    }
}

/// Register/unregister the macOS login item. Other platforms report that the
/// control is unsupported rather than pretending it worked.
pub(crate) fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        login_item::set_enabled(enabled)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = enabled;
        Err("Launch at Login is only available on macOS".to_string())
    }
}

/// Bring the main window back to the foreground. Closing it hides the window
/// instead of destroying it, so the P2P listener keeps running in the tray.
/// On macOS the app stays in `ActivationPolicy::Accessory` so the Dock stays
/// clean even when the window is open.
pub(crate) fn reveal_window(app: &tauri::AppHandle) {
    #[cfg(desktop)]
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::msg_send;
        use objc2::runtime::{AnyClass, AnyObject};
        unsafe {
            if let Some(cls) = AnyClass::get(c"NSApplication") {
                let ns_app: *mut AnyObject = msg_send![cls, sharedApplication];
                if !ns_app.is_null() {
                    let _: () = msg_send![ns_app, activateIgnoringOtherApps: true];
                }
            }
        }
    }
    #[cfg(not(desktop))]
    let _ = app;
}

/// Everything the tray menu displays that can change while the app runs.
/// The signature is compared before rebuilding so an open menu is left alone
/// unless something visible actually changed.
#[cfg(desktop)]
#[derive(Debug, Clone)]
struct TraySnapshot {
    quick_share: bool,
    receiving_paused: bool,
    nearby_total: usize,
    nearby: Vec<(String, String)>,
    recent: Vec<String>,
    login_item: Option<bool>,
}

#[cfg(desktop)]
fn login_item_state() -> Option<bool> {
    #[cfg(target_os = "macos")]
    {
        login_item::is_enabled()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

#[cfg(desktop)]
impl TraySnapshot {
    fn initial() -> Self {
        Self {
            quick_share: true,
            receiving_paused: false,
            nearby_total: 0,
            nearby: Vec::new(),
            recent: Vec::new(),
            login_item: login_item_state(),
        }
    }

    fn signature(&self) -> String {
        let mut signature = format!(
            "quick_share={};paused={};nearby_total={};login={:?}",
            self.quick_share, self.receiving_paused, self.nearby_total, self.login_item
        );
        for (id, label) in &self.nearby {
            signature.push_str(&format!(";peer:{id}:{label}"));
        }
        for label in &self.recent {
            signature.push_str(&format!(";recent:{label}"));
        }
        signature
    }
}

#[cfg(desktop)]
fn recent_drop_label(record: &crate::models::TransferRecord) -> String {
    let name = record
        .items
        .first()
        .map(|item| item.relative_path.rsplit(['/', '\\']).next().unwrap_or(""))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Transfer");
    let direction = match record.direction.as_str() {
        "receive" => "Received",
        "send" => "Sent",
        _ => "Transfer",
    };
    format!("{name} · {direction}")
}

#[cfg(desktop)]
async fn tray_snapshot(app: &tauri::AppHandle) -> TraySnapshot {
    let mut snapshot = TraySnapshot {
        quick_share: true,
        receiving_paused: false,
        nearby_total: 0,
        nearby: Vec::new(),
        recent: Vec::new(),
        login_item: login_item_state(),
    };

    if let Some(engine) = app.try_state::<Arc<Engine>>()
        && let Some(state) = engine.cached()
    {
        let settings = state.storage.settings().await;
        snapshot.quick_share = settings.quick_share_enabled;
        snapshot.receiving_paused = settings.receiving_paused;

        for peer in state.peers().await.into_iter().filter(|p| p.is_nearby_lan) {
            snapshot.nearby_total += 1;
            if snapshot.nearby.len() < NEARBY_MENU_LIMIT {
                let label = if peer.name.trim().is_empty() {
                    let short: String = peer.endpoint_id.chars().take(8).collect();
                    if short.is_empty() {
                        "Unknown device".to_string()
                    } else {
                        short
                    }
                } else {
                    peer.name.trim().to_string()
                };
                snapshot.nearby.push((peer.endpoint_id, label));
            }
        }

        for record in state
            .storage
            .transfer_history()
            .await
            .into_iter()
            .take(RECENT_MENU_LIMIT)
        {
            snapshot.recent.push(recent_drop_label(&record));
        }
    }

    snapshot
}

/// Build the menu-bar menu from a snapshot of the app state.
#[cfg(desktop)]
fn tray_menu<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    snapshot: &TraySnapshot,
) -> tauri::Result<tauri::menu::Menu<R>> {
    #[cfg(target_os = "macos")]
    use tauri::menu::CheckMenuItem;
    use tauri::menu::{AboutMetadata, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};

    let quick_share = if snapshot.quick_share { "On" } else { "Off" };
    let status_text = if snapshot.receiving_paused {
        format!(
            "OpenDrop · Receiving paused · Quick Share {quick_share} · {} nearby",
            snapshot.nearby_total
        )
    } else {
        format!(
            "OpenDrop · Ready · Quick Share {quick_share} · {} nearby",
            snapshot.nearby_total
        )
    };
    let status = MenuItem::with_id(app, "status", status_text, false, None::<&str>)?;
    let sep_top = PredefinedMenuItem::separator(app)?;
    let show = MenuItem::with_id(app, "show", "Open OpenDrop", true, None::<&str>)?;
    let send = MenuItem::with_id(app, "send", "New Drop / Send Files…", true, None::<&str>)?;

    let nearby_menu = Submenu::new(app, "Nearby devices", true)?;
    if snapshot.nearby.is_empty() {
        let none = MenuItem::with_id(
            app,
            "nearby-empty",
            "No devices nearby",
            false,
            None::<&str>,
        )?;
        nearby_menu.append(&none)?;
    } else {
        for (endpoint_id, label) in &snapshot.nearby {
            let item = MenuItem::with_id(
                app,
                format!("peer:{endpoint_id}"),
                label,
                true,
                None::<&str>,
            )?;
            nearby_menu.append(&item)?;
        }
    }

    let recent_menu = Submenu::new(app, "Recent drops", true)?;
    if snapshot.recent.is_empty() {
        let none = MenuItem::with_id(app, "recent-empty", "No recent drops", false, None::<&str>)?;
        recent_menu.append(&none)?;
    } else {
        for (index, label) in snapshot.recent.iter().enumerate() {
            let item =
                MenuItem::with_id(app, format!("recent:{index}"), label, false, None::<&str>)?;
            recent_menu.append(&item)?;
        }
    }

    let sep_mid = PredefinedMenuItem::separator(app)?;
    let pause_label = if snapshot.receiving_paused {
        "Resume Receiving"
    } else {
        "Pause Receiving"
    };
    let pause = MenuItem::with_id(app, "pause", pause_label, true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "Settings…", true, None::<&str>)?;
    #[cfg(target_os = "macos")]
    let login = match snapshot.login_item {
        Some(enabled) => Some(CheckMenuItem::with_id(
            app,
            "login",
            "Launch at Login",
            true,
            enabled,
            None::<&str>,
        )?),
        None => None,
    };
    let sep_bottom = PredefinedMenuItem::separator(app)?;
    let about = PredefinedMenuItem::about(
        app,
        Some("About OpenDrop"),
        Some(AboutMetadata {
            name: Some("OpenDrop".to_string()),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
            short_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            comments: Some(
                "Zero-infrastructure, cross-network P2P file and folder transfer".to_string(),
            ),
            website: Some("https://opendrop-app.pages.dev/".to_string()),
            ..Default::default()
        }),
    )?;
    let quit = MenuItem::with_id(app, "quit", "Quit OpenDrop", true, Some("CmdOrCtrl+Q"))?;

    let mut items: Vec<&dyn IsMenuItem<R>> = vec![
        &status,
        &sep_top,
        &show,
        &send,
        &nearby_menu,
        &recent_menu,
        &sep_mid,
        &pause,
        &settings,
    ];
    #[cfg(target_os = "macos")]
    if let Some(login) = &login {
        items.push(login);
    }
    items.extend([&sep_bottom as &dyn IsMenuItem<R>, &about, &quit]);

    Menu::with_items(app, &items)
}

/// Rebuild the menu-bar menu when the visible state changed. Mobile has no
/// tray, so the helper is a no-op there and callers stay platform-neutral.
#[cfg(desktop)]
pub(crate) async fn refresh_tray_menu(app: &tauri::AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let snapshot = tray_snapshot(app).await;
    let signature = snapshot.signature();
    let unchanged = TRAY_MENU_SIGNATURE
        .lock()
        .map(|guard| guard.as_deref() == Some(signature.as_str()))
        .unwrap_or(false);
    if unchanged {
        return;
    }
    match tray_menu(app, &snapshot) {
        Ok(menu) => {
            if let Err(err) = tray.set_menu(Some(menu)) {
                eprintln!("opendrop: failed to update tray menu: {err}");
                return;
            }
            if let Ok(mut guard) = TRAY_MENU_SIGNATURE.lock() {
                *guard = Some(signature);
            }
        }
        Err(err) => eprintln!("opendrop: failed to build tray menu: {err}"),
    }
}

#[cfg(not(desktop))]
pub(crate) async fn refresh_tray_menu(_app: &tauri::AppHandle) {}

#[cfg(desktop)]
async fn toggle_receiving_paused(app: &tauri::AppHandle) -> Result<(), String> {
    let engine = app
        .try_state::<Arc<Engine>>()
        .ok_or_else(|| "engine state is not managed".to_string())?
        .inner()
        .clone();
    let state = engine.state().await?;
    let mut settings = state.storage.settings().await;
    settings.receiving_paused = !settings.receiving_paused;
    state
        .update_settings(settings)
        .await
        .map_err(|err| format!("{err:#}"))?;
    Ok(())
}

/// macOS menu-bar item. Desktop only: the tray-icon feature is compiled on all
/// platforms, but a tray has no meaning on mobile.
#[cfg(desktop)]
fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::tray::TrayIconBuilder;

    let snapshot = TraySnapshot::initial();
    let menu = tray_menu(app.handle(), &snapshot)?;

    // A plain left click opens the menu (the default with a menu attached).
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("OpenDrop")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => reveal_window(app),
            "send" => {
                // Bring the window forward first, then ask the WebView to land
                // on the staging tab. The listener is registered once at boot
                // and survives the window being hidden to the tray.
                reveal_window(app);
                let _ = tauri::Emitter::emit(app, "tray-navigate", "send");
            }
            "settings" => {
                reveal_window(app);
                let _ = tauri::Emitter::emit(app, "tray-navigate", "settings");
            }
            "pause" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = toggle_receiving_paused(&app).await {
                        eprintln!("opendrop: failed to toggle receiving pause: {err}");
                    }
                    refresh_tray_menu(&app).await;
                });
            }
            "login" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    #[cfg(target_os = "macos")]
                    if let Some(current) = login_item::is_enabled()
                        && let Err(err) = login_item::set_enabled(!current)
                    {
                        eprintln!("opendrop: failed to update Launch at Login: {err}");
                    }
                    refresh_tray_menu(&app).await;
                });
            }
            "quit" => app.exit(0),
            id if id.starts_with("peer:") => {
                reveal_window(app);
                let _ = tauri::Emitter::emit(app, "tray-navigate", "devices");
            }
            _ => {}
        });

    // macOS draws a template image by its alpha alone and tints it for the
    // light or dark menu bar, so the artwork has to be the mark on a
    // transparent background. The app icon is a full-colour square plate, and
    // handing it to the tray is exactly why the menu bar showed a solid block.
    #[cfg(target_os = "macos")]
    {
        let tray_icon =
            tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?;
        builder = builder.icon_templated(tray_icon);
    }
    // Other desktop targets keep the app icon: the template convention is
    // macOS-only, and a transparent monochrome mark would vanish there.
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    if let Ok(mut guard) = TRAY_MENU_SIGNATURE.lock() {
        *guard = Some(snapshot.signature());
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_http::init());

    // Both plugins are compiled only on desktop, so registering them on mobile
    // would reference crates that are not in the dependency graph.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init());

    // `tauri::generate_handler!` cannot contain `#[cfg]` attributes, so the
    // Android-only command is spliced in through this wrapper instead of
    // duplicating the command list for the mobile build.
    //
    // The extras are captured as `tt` rather than `path` on purpose: a `path`
    // metavariable reaches the proc macro wrapped in an invisible group, which
    // stops it rewriting `commands::name` into `commands::__cmd__name`.
    macro_rules! opendrop_invoke_handler {
        ($($extra:tt)*) => {
            tauri::generate_handler![
                commands::get_identity,
                commands::get_settings,
                commands::update_settings,
                commands::get_peers,
                commands::pair_with_peer,
                commands::get_local_addrs,
                commands::get_direct_addresses,
                commands::get_connection_check,
                commands::get_storage_info,
                commands::cleanup_partial_files,
                commands::connect_manual_peer,
                commands::respond_to_pair_request,
                commands::remove_paired_peer,
                commands::send_paths,
                commands::push_clipboard_text,
                commands::set_live_clipboard_sync,
                commands::set_clipboard_watcher_active,
                commands::get_clipboard_history,
                commands::clear_clipboard_history,
                commands::push_phone_notification,
                commands::get_phone_notifications,
                commands::clear_phone_notifications,
                commands::take_pending_android_clipboard,
                commands::ack_pending_android_clipboard,
                commands::get_launch_at_login_status,
                commands::set_launch_at_login,
                commands::open_login_items_settings,
                commands::cancel_transfer,
                commands::respond_to_offer,
                commands::decline_offer,
                commands::get_transfer_history,
                commands::clear_transfer_history,
                commands::cleanup_staged_paths,
                commands::prepare_staged_paths,
                commands::measure_paths,
                commands::prewarm_paths,
                commands::get_quickshare_peers,
                commands::send_to_quickshare,
                $($extra)*
            ]
        };
    }

    // Bound straight onto the builder: a free-standing `let` leaves the
    // generated closure's runtime parameter uninferred.
    #[cfg(target_os = "android")]
    let builder = builder.invoke_handler(opendrop_invoke_handler!(
        android_update::download_android_update
    ));
    #[cfg(not(target_os = "android"))]
    let builder = builder.invoke_handler(opendrop_invoke_handler!());

    builder
        .setup(|app| {
            // Never boot the network engine here: `setup` runs on the main
            // thread, and an error would abort startup with no window and no
            // way to retry. `Engine::state` boots on first use instead, so the
            // window paints immediately and a failure is recoverable from the
            // boot screen.
            app.manage(Arc::new(Engine::new(app.handle().clone())));
            #[cfg(target_os = "macos")]
            {
                // Keep OpenDrop strictly in the menu bar on macOS: no Dock icon
                // and no window at launch until the user opens it from the menu
                // bar (or an incoming request needs attention). `Info.plist`
                // also sets `LSUIElement` so bundled launches never flash the
                // Dock icon before `setup` runs.
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            #[cfg(desktop)]
            {
                setup_tray(app)?;
                // Managed before the auto-start task so an `update_settings`
                // toggle that races boot still finds the same receiver.
                let manager = Arc::new(quickshare::QuickShareManager::new(app.handle().clone()));
                app.manage(manager.clone());
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let engine = handle.state::<Arc<Engine>>().inner().clone();
                    match engine.state().await {
                        Ok(state) => {
                            let quick_share = state.storage.settings().await.quick_share_enabled;
                            // Boot paints the tray before settings are readable,
                            // so correct the menu once the engine is up.
                            crate::refresh_tray_menu(&handle).await;
                            if quick_share && let Err(err) = manager.start().await {
                                eprintln!(
                                    "opendrop: Quick Share receiver failed to start: {err:#}"
                                );
                            }
                        }
                        Err(err) => eprintln!(
                            "opendrop: Quick Share cannot resolve its download directory: {err}"
                        ),
                    }
                });
                // Keep nearby devices, recent drops and status fresh while the
                // menu sits in the background.
                let refresh_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
                        crate::refresh_tray_menu(&refresh_handle).await;
                    }
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // Closing the window must not stop the P2P listener.
                api.prevent_close();
                // Hiding an NSWindow that is still in native fullscreen strands
                // its Space: macOS keeps the Space on screen but the window no
                // longer paints into it, so the user is left staring at a black
                // "OpenDrop" fullscreen window that renders nothing. Leave
                // fullscreen first, let the animation settle, then hide.
                #[cfg(target_os = "macos")]
                if window.is_fullscreen().unwrap_or(false) {
                    let window = window.clone();
                    let _ = window.set_fullscreen(false);
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(FULLSCREEN_SETTLE).await;
                        let _ = window.hide();
                    });
                    return;
                }
                let _ = window.hide();
            }
            #[cfg(not(desktop))]
            let _ = (window, event);
        })
        .build(tauri::generate_context!())
        .expect("error while building OpenDrop")
        .run(|app_handle, event| match event {
            // Quitting from a native fullscreen Space is the other half of the
            // black-screen report: the process exits while its NSWindow is
            // still fullscreen, macOS keeps the Space alive, and the user is
            // left with an empty black "OpenDrop" window. Hold the exit, leave
            // fullscreen, let the animation finish, then quit for real.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::ExitRequested { api, .. } => {
                use std::sync::atomic::Ordering;
                match EXIT_HANDSHAKE.load(Ordering::SeqCst) {
                    // Released: let the queued exit through.
                    2 => return,
                    // Still animating out of fullscreen: keep holding.
                    1 => {
                        api.prevent_exit();
                        return;
                    }
                    _ => {}
                }
                if let Some(window) = app_handle.get_webview_window("main")
                    && window.is_fullscreen().unwrap_or(false)
                {
                    EXIT_HANDSHAKE.store(1, Ordering::SeqCst);
                    api.prevent_exit();
                    let _ = window.set_fullscreen(false);
                    let handle = app_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(FULLSCREEN_SETTLE).await;
                        EXIT_HANDSHAKE.store(2, Ordering::SeqCst);
                        handle.exit(0);
                    });
                }
            }
            // While the background sync service is running, closing the app
            // task destroys the activity but must not tear down the Rust
            // engine: notifications, retries and clipboard sync keep running in
            // the same process. A later launch recreates the window below.
            #[cfg(target_os = "android")]
            tauri::RunEvent::ExitRequested { api, .. } => {
                if crate::android_bridge::service_active() {
                    api.prevent_exit();
                }
            }
            #[cfg(target_os = "android")]
            tauri::RunEvent::ActivityRequested { activity_id, .. } => {
                if app_handle.get_webview_window("main").is_none() {
                    let created = tauri::WebviewWindowBuilder::new(
                        app_handle,
                        "main",
                        tauri::WebviewUrl::App("index.html".into()),
                    )
                    .title("OpenDrop")
                    .activity_id(activity_id)
                    .build();
                    if let Err(err) = created {
                        eprintln!("opendrop: could not recreate the Android window: {err}");
                    }
                }
            }
            tauri::RunEvent::Exit => {
                #[cfg(desktop)]
                if let Some(manager) = app_handle.try_state::<Arc<quickshare::QuickShareManager>>()
                {
                    tauri::async_runtime::block_on(manager.stop());
                }
                if let Some(engine) = app_handle.try_state::<Arc<Engine>>()
                    && let Some(state) = engine.cached()
                {
                    tauri::async_runtime::block_on(p2p::shutdown(&state));
                }
            }
            // macOS sends this when the Dock icon is clicked while no window is
            // visible, which is the normal state after closing to the tray.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => reveal_window(app_handle),
            _ => {}
        });
}

#[cfg(all(test, target_os = "macos"))]
mod tray_icon_tests {
    /// The menu bar renders a *template* image: macOS uses the alpha channel
    /// only and tints it, so the asset must be the mark alone on transparency.
    /// A decode failure here aborts `setup_tray`, which aborts launch, so the
    /// asset is checked rather than trusted.
    #[test]
    fn template_decodes_square_and_retina_sized() {
        let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
            .expect("tray-template.png must decode");
        assert_eq!(icon.width(), icon.height(), "tray icons must be square");
        // 36px = 18pt at 2x, the menu-bar mark size.
        assert_eq!(icon.width(), 36, "tray icon must be 36x36");
    }

    /// The previous asset was a thin outline fragment that read as a hollow
    /// stroke. The full mark has real body: at least a fifth of the canvas
    /// should be opaque.
    #[test]
    fn template_is_a_solid_mark() {
        let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
            .expect("tray-template.png must decode");
        let rgba = icon.rgba();
        let total = (icon.width() * icon.height()) as usize;
        let opaque = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] >= 128)
            .count();
        assert!(
            opaque * 5 >= total,
            "tray mark is too thin: {opaque} of {total} pixels are opaque"
        );
    }

    /// A template image with an opaque backdrop draws as a solid block in the
    /// menu bar, which is the bug this asset replaces. The corners must be
    /// fully transparent.
    #[test]
    fn template_has_a_transparent_background() {
        let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
            .expect("tray-template.png must decode");
        let rgba = icon.rgba();
        let w = icon.width() as usize;
        let corners = [0usize, w - 1, (w - 1) * w, w * w - 1];
        for corner in corners {
            let alpha = rgba[corner * 4 + 3];
            assert_eq!(alpha, 0, "corner {corner} is not transparent");
        }
    }
}
