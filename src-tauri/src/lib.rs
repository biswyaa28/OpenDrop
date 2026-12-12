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

    // macOS draws a template image by its alpha alone and tints it for the
    // light or dark menu bar, so the artwork has to be the mark on a
    // transparent background. The app icon is a full-colour square plate, and
    // handing it to the tray is exactly why the menu bar showed a solid block.
    #[cfg(target_os = "macos")]
    {
        let tray_icon =
            tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))?;
        builder = builder.icon(tray_icon).icon_as_template(true);
    }
    // Other desktop targets keep the app icon: the template convention is
    // macOS-only, and a transparent monochrome mark would vanish there.
    #[cfg(not(target_os = "macos"))]
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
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
                            let quick_share = state.storage.settings().await.quick_share_enabled;
                            // Boot paints the tray before settings are readable,
                            // so correct the menu's status line once here.
                            crate::set_tray_status(&handle, quick_share);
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
        // 44px = 22pt at 2x, the tray-icon cap; smaller is soft on Retina.
        assert!(icon.width() >= 44, "tray icon is too small for Retina");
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
