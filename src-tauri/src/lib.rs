mod commands;
mod discovery;
mod engine;
mod file_names;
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

/// Tray id, shared with the progress publisher that writes the menu-bar title.
/// Desktop-only because mobile targets have no tray to address.
#[cfg(desktop)]
pub(crate) const TRAY_ID: &str = "opendrop";

/// Bring the main window back to the foreground. Closing it hides the window
/// instead of destroying it, so the P2P listener keeps running in the tray.
pub(crate) fn reveal_window(app: &tauri::AppHandle) {
    #[cfg(desktop)]
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    #[cfg(not(desktop))]
    let _ = app;
}

/// Build the menu-bar menu. Kept separate so a settings change can rebuild the
/// status line without tearing the tray icon down.
#[cfg(desktop)]
fn tray_menu<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    quick_share: bool,
) -> tauri::Result<tauri::menu::Menu<R>> {
    use tauri::menu::{Menu, MenuItem};

    let state = if quick_share { "On" } else { "Off" };
    let status = MenuItem::with_id(
        app,
        "status",
        format!("OpenDrop • Ready (Quick Share {state})"),
        false,
        None::<&str>,
    )?;
    let show = MenuItem::with_id(app, "show", "Open OpenDrop", true, None::<&str>)?;
    let send = MenuItem::with_id(app, "send", "Send Files…", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit OpenDrop", true, None::<&str>)?;

    Menu::with_items(app, &[&status, &show, &send, &quit])
}

/// Rewrite the menu's status item after the Quick Share preference changes.
/// Mobile has no tray, so the helper is a no-op there and callers stay
/// platform-neutral.
pub(crate) fn set_tray_status(app: &tauri::AppHandle, quick_share: bool) {
    #[cfg(desktop)]
    if let Some(tray) = app.tray_by_id(TRAY_ID)
        && let Ok(menu) = tray_menu(app, quick_share)
    {
        let _ = tray.set_menu(Some(menu));
    }
    #[cfg(not(desktop))]
    let _ = (app, quick_share);
}

/// macOS menu-bar item. Desktop only: the tray-icon feature is compiled on all
/// platforms, but a tray has no meaning on mobile.
#[cfg(desktop)]
fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let menu = tray_menu(app.handle(), true)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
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
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                reveal_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
        // A template image lets macOS tint the icon for light/dark menu bars.
        #[cfg(target_os = "macos")]
        {
            builder = builder.icon_as_template(true);
        }
    }

    builder.build(app)?;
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
                commands::connect_manual_peer,
                commands::respond_to_pair_request,
                commands::remove_paired_peer,
                commands::send_paths,
                commands::send_text_snippet,
                commands::push_clipboard_text,
                commands::set_live_clipboard_sync,
                commands::set_clipboard_watcher_active,
                commands::get_clipboard_history,
                commands::clear_clipboard_history,
                commands::push_phone_notification,
                commands::get_phone_notifications,
                commands::clear_phone_notifications,
                commands::cancel_transfer,
                commands::respond_to_offer,
                commands::decline_offer,
                commands::get_transfer_history,
                commands::clear_transfer_history,
                commands::cleanup_staged_paths,
                commands::prepare_staged_paths,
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
            #[cfg(desktop)]
            {
                // Managed before the auto-start task so an `update_settings`
                // toggle that races boot still finds the same receiver.
                let manager = Arc::new(quickshare::QuickShareManager::new(app.handle().clone()));
                app.manage(manager.clone());
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let engine = handle.state::<Arc<Engine>>().inner().clone();
                    match engine.state().await {
                        Ok(state) => {
                            let quick_share =
                                state.storage.settings().await.quick_share_enabled;
                            // Boot paints the tray before settings are readable,
                            // so correct the menu's status line once here.
                            crate::set_tray_status(&handle, quick_share);
                            if quick_share
                                && let Err(err) = manager.start().await
                            {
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
            }
            #[cfg(desktop)]
            setup_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(desktop)]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // Closing the window must not stop the P2P listener.
                api.prevent_close();
                let _ = window.hide();
            }
            #[cfg(not(desktop))]
            let _ = (window, event);
        })
        .build(tauri::generate_context!())
        .expect("error while building OpenDrop")
        .run(|app_handle, event| match event {
            tauri::RunEvent::Exit => {
                #[cfg(desktop)]
                if let Some(manager) = app_handle.try_state::<Arc<quickshare::QuickShareManager>>() {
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
