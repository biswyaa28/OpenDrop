//! Android-only JNI bridge between the headless Kotlin components (foreground
//! sync service, notification listener, clipboard trampoline) and the Rust
//! engine.
//!
//! Kotlin keeps a small durable fallback queue for the rare case where the
//! process was restarted by the service before Tauri initialized. When the
//! engine is attached, notifications are durably appended to a small inbox
//! file synchronously, then drained into the persisted Activity feed and the
//! retrying outbox on a background task.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jstring};
use jni::{JNIEnv, JavaVM};

use crate::models::PhoneNotification;
use crate::p2p::{self, AppState};

const INBOX_FILE: &str = "android-notification-inbox.jsonl";
const INBOX_MAX_BYTES: usize = 512 * 1024;
const INBOX_KEEP_LINES: usize = 50;

static APP_STATE: OnceLock<Weak<AppState>> = OnceLock::new();
static SERVICE_ACTIVE: AtomicBool = AtomicBool::new(false);
static SYNC_PAUSED: AtomicBool = AtomicBool::new(false);
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static JAVA_CONTEXT: Mutex<Option<JavaContext>> = Mutex::new(None);
static INBOX_LOCK: Mutex<()> = Mutex::new(());

struct JavaContext {
    vm: JavaVM,
    context: GlobalRef,
}

/// Remember the running engine so JNI calls can reach it without booting the
/// lazy engine from a background thread. Called once from `p2p::initialize`.
pub fn attach_app_state(state: &Arc<AppState>) {
    let _ = APP_STATE.set(Arc::downgrade(state));
    if !state.data_dir.as_os_str().is_empty() {
        let _ = DATA_DIR.set(state.data_dir.clone());
    }
    spawn_drain_inbox(state.clone());
}

fn app_state() -> Option<Arc<AppState>> {
    APP_STATE.get().and_then(Weak::upgrade)
}

/// Whether the always-on sync foreground service currently owns the process
/// lifecycle. Used to keep Tauri's event loop alive after the activity closes.
pub fn service_active() -> bool {
    SERVICE_ACTIVE.load(Ordering::Relaxed)
}

/// Notification mirroring / clipboard capture is paused from the ongoing
/// notification until the user resumes it.
pub fn sync_paused() -> bool {
    SYNC_PAUSED.load(Ordering::Relaxed)
}

fn data_dir() -> Option<PathBuf> {
    DATA_DIR
        .get()
        .cloned()
        .or_else(|| app_state().map(|state| state.data_dir.clone()))
}

fn parse_notification(raw: &str) -> Option<PhoneNotification> {
    serde_json::from_str::<PhoneNotification>(raw).ok()
}

/// Append one notification line to the durable inbox, bounding the file size
/// so a stuck retry cannot grow it without limit.
fn append_inbox(data_dir: &Path, notification: &PhoneNotification) -> bool {
    let Ok(line) = serde_json::to_string(notification) else {
        return false;
    };
    let path = data_dir.join(INBOX_FILE);
    let _guard = match INBOX_LOCK.lock() {
        Ok(guard) => guard,
        Err(_) => return false,
    };
    if let Ok(metadata) = std::fs::metadata(&path)
        && metadata.len() > INBOX_MAX_BYTES as u64
    {
        let existing = std::fs::read_to_string(&path).unwrap_or_default();
        let kept: Vec<&str> = existing
            .lines()
            .rev()
            .take(INBOX_KEEP_LINES)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let _ = std::fs::write(&path, kept.join("\n") + "\n");
    }
    let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        return false;
    };
    file.write_all(line.as_bytes()).is_ok() && file.write_all(b"\n").is_ok()
}

fn spawn_drain_inbox(state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        let path = state.data_dir.join(INBOX_FILE);
        let Ok(contents) = std::fs::read_to_string(&path) else {
            return;
        };
        for line in contents.lines() {
            if let Some(notification) = parse_notification(line) {
                let _ = p2p::android_deliver_notification(&state, notification).await;
            }
        }
        // Clear only when no new notification was appended while draining.
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        if current == contents {
            let _ = std::fs::remove_file(&path);
        }
    });
}

fn string_from_jni(env: &mut JNIEnv, value: &JString) -> Option<String> {
    env.get_string(value)
        .ok()
        .map(|text| text.to_string_lossy().into_owned())
}

/// Post the local "Clipboard received" notification from Kotlin when an
/// inbound clip arrives while the app is not visible. Kotlin itself decides
/// whether the activity is foregrounded and skips the notification if so.
pub fn notify_clipboard_available() {
    if sync_paused() {
        return;
    }
    let Ok(guard) = JAVA_CONTEXT.lock() else {
        return;
    };
    let Some(entry) = guard.as_ref() else {
        return;
    };
    let Ok(mut env) = entry.vm.attach_current_thread() else {
        return;
    };
    let Ok(class) = env.find_class("com/opendrop/app/LocalClipboardNotifier") else {
        let _ = env.exception_clear();
        return;
    };
    if let Err(err) = env.call_static_method(
        class,
        "showClipboardReady",
        "(Landroid/content/Context;)V",
        &[JValue::Object(entry.context.as_obj())],
    ) {
        let _ = env.exception_clear();
        eprintln!("opendrop: could not post clipboard-ready notification: {err}");
    }
}

// ---------------------------------------------------------------------------
// JNI entry points called by Kotlin `NativeSync`
// ---------------------------------------------------------------------------

/// Cache the JavaVM/application context and the app data directory so the
/// service and listener can reach Rust before or after the WebView exists.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_init(
    mut env: JNIEnv,
    _class: JClass,
    context: JObject,
    data_dir: JString,
) {
    if let Some(path) = string_from_jni(&mut env, &data_dir)
        && !path.is_empty()
    {
        let _ = DATA_DIR.set(PathBuf::from(path));
    }
    let Ok(vm) = env.get_java_vm() else {
        return;
    };
    let Ok(context) = env.new_global_ref(&context) else {
        return;
    };
    if let Ok(mut guard) = JAVA_CONTEXT.lock() {
        *guard = Some(JavaContext { vm, context });
    }
}

/// Durably queue one notification from the headless listener. Returns false
/// when the Tauri runtime is not attached yet so Kotlin keeps its fallback
/// copy instead of dropping it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_deliverNotification(
    mut env: JNIEnv,
    _class: JClass,
    payload: JString,
) -> jboolean {
    let Some(raw) = string_from_jni(&mut env, &payload) else {
        return JNI_FALSE;
    };
    let Some(notification) = parse_notification(&raw) else {
        return JNI_FALSE;
    };
    let Some(state) = app_state() else {
        return JNI_FALSE;
    };
    if !append_inbox(&state.data_dir, &notification) {
        return JNI_FALSE;
    }
    spawn_drain_inbox(state);
    JNI_TRUE
}

/// Dismissed notification from the phone: update the persisted feed too.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_deliverNotificationRemoved(
    mut env: JNIEnv,
    _class: JClass,
    key: JString,
) {
    let Some(key) = string_from_jni(&mut env, &key) else {
        return;
    };
    if key.is_empty() {
        return;
    }
    if let Some(state) = app_state() {
        p2p::android_dismiss_notification(&state, &key);
    }
}

/// Push clipboard text captured from the notification action or Quick Settings
/// tile when no foreground WebView handled it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_pushClipboardText(
    mut env: JNIEnv,
    _class: JClass,
    text: JString,
) -> jboolean {
    let Some(text) = string_from_jni(&mut env, &text) else {
        return JNI_FALSE;
    };
    if text.trim().is_empty() {
        return JNI_TRUE;
    }
    if text.len() > 256 * 1024 {
        return JNI_TRUE;
    }
    let Some(state) = app_state() else {
        return JNI_FALSE;
    };
    tauri::async_runtime::spawn(async move {
        if let Err(err) = p2p::push_clipboard_text(&state, text).await {
            eprintln!("opendrop: headless clipboard push failed: {err:#}");
        }
    });
    JNI_TRUE
}

/// Foreground sync service started/stopped. Keeping this in Rust lets the
/// event loop stay alive when the last Android activity is destroyed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_setServiceActive(
    _env: JNIEnv,
    _class: JClass,
    active: jboolean,
) {
    let active = active != 0;
    SERVICE_ACTIVE.store(active, Ordering::Relaxed);
    if !active && let Some(state) = app_state() {
        use tauri::Manager;
        // "Turn off" from the notification stops the service after the activity
        // is gone. With no window left and the service stopped, let the event
        // loop (and process) exit instead of lingering as an idle daemon.
        if state.app.get_webview_window("main").is_none() {
            state.app.exit(0);
        }
    }
}

/// Pause/resume background capture from the ongoing notification.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_setPaused(
    _env: JNIEnv,
    _class: JClass,
    paused: jboolean,
) {
    SYNC_PAUSED.store(paused != 0, Ordering::Relaxed);
}

/// "Turn off" from the ongoing notification: disable both sync toggles in the
/// persisted settings when the engine is available. Kotlin also records a
/// pending flag so the next WebView mount can reconcile if Rust was not up.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_disableSync(_env: JNIEnv, _class: JClass) {
    let Some(state) = app_state() else {
        return;
    };
    tauri::async_runtime::spawn(async move {
        let mut settings = state.storage.settings().await;
        settings.notification_sync = false;
        settings.clipboard_sync = false;
        if let Err(err) = state.update_settings(settings).await {
            eprintln!("opendrop: could not disable sync from notification: {err:#}");
        }
    });
}

/// Read and consume the newest inbound clipboard text queued for Android. Used
/// by the local "Copy" notification action trampoline, which may run without a
/// WebView.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_opendrop_app_NativeSync_takePendingClipboard(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let text = if let Some(state) = app_state() {
        state
            .take_pending_android_clipboard()
            .into_iter()
            .next()
            .unwrap_or_default()
    } else if let Some(dir) = data_dir() {
        p2p::take_pending_android_clipboard_file(&dir).unwrap_or_default()
    } else {
        String::new()
    };
    env.new_string(text)
        .map(|value| value.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
