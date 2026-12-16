#![cfg(target_os = "android")]

use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::AsyncWriteExt;

/// Only release assets from this repository or its Cloudflare Pages mirror may
/// be installed. The manifest URL is attacker-controlled data once fetched, so
/// the prefix is checked here instead of trusting the TypeScript caller.
///
/// The GitHub prefix is still accepted for legacy manifests and manual
/// overrides; newer manifests prefer the Pages `cdn_url`.
const ALLOWED_URL_PREFIXES: [&str; 2] = [
    "https://github.com/biswyaa28/OpenDrop/releases/",
    "https://opendrop-downloads.pages.dev/",
];

/// Emitting per chunk would flood the IPC bridge on a fast connection.
const PROGRESS_EMIT_INTERVAL_BYTES: u64 = 100 * 1024;

#[derive(Clone, Serialize)]
struct AndroidUpdateProgress {
    downloaded: u64,
    total: Option<u64>,
}

/// Delete APKs left in the staging directory by an earlier attempt, a crashed
/// run or an install the user abandoned. The installer is only ever pointed at
/// the file this call just wrote, so a stale package can never be handed over.
async fn clear_stale_apks(dir: &std::path::Path) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        let is_apk = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("apk"));
        if !is_apk {
            continue;
        }
        if let Err(err) = tokio::fs::remove_file(&path).await {
            eprintln!(
                "opendrop: could not delete stale update APK {}: {err}",
                path.display()
            );
        }
    }
}

/// Stream the release APK into the app cache and return its absolute path.
///
/// Release assets send no CORS headers and the WebView cannot write to the
/// cache directory, so the download runs here (normally from the Cloudflare
/// Pages mirror, with GitHub releases as the fallback). The digest is computed
/// as the bytes arrive rather than in a second pass over a multi-megabyte file.
#[tauri::command]
pub async fn download_android_update(
    app: AppHandle,
    url: String,
    expected_sha256: Option<String>,
) -> Result<String, String> {
    if !ALLOWED_URL_PREFIXES
        .iter()
        .any(|prefix| url.starts_with(prefix))
    {
        return Err(format!(
            "Refusing update download from untrusted URL: {url}"
        ));
    }

    let cache_dir = app
        .path()
        .app_cache_dir()
        .map_err(|e| format!("Failed to resolve Android cache directory: {e}"))?;
    // `app_cache_dir()` is `Context.getCacheDir()` on Android, and
    // `<cache-path name="cache" path="." />` in `res/xml/file_paths.xml`
    // exposes the whole cache root so the FileProvider can serve this file.
    let updates_dir = cache_dir.join("updates");
    tokio::fs::create_dir_all(&updates_dir)
        .await
        .map_err(|e| format!("Failed to create updates directory: {e}"))?;

    // Clear leftovers before writing, so a previous release never lingers in
    // the cache and the installer can only ever see the verified bytes below.
    clear_stale_apks(&updates_dir).await;

    let apk_path = updates_dir.join("OpenDrop-update.apk");

    let client = reqwest::Client::builder()
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Update request failed: {e}"))?;

    if !response.status().is_success() {
        return Err(format!("Update server returned HTTP {}", response.status()));
    }

    let total = response.content_length();
    let mut stream = response.bytes_stream();

    let mut file = tokio::fs::File::create(&apk_path)
        .await
        .map_err(|e| format!("Failed to create APK file: {e}"))?;

    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut bytes_since_emit: u64 = 0;

    let _ = app.emit(
        "android-update-progress",
        AndroidUpdateProgress {
            downloaded: 0,
            total,
        },
    );

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                // A half-written APK must never be left behind for the
                // installer to pick up on a later attempt.
                let _ = tokio::fs::remove_file(&apk_path).await;
                return Err(format!("Download stream interrupted: {e}"));
            }
        };

        if let Err(e) = file.write_all(&chunk).await {
            let _ = tokio::fs::remove_file(&apk_path).await;
            return Err(format!("Failed to write APK chunk: {e}"));
        }

        hasher.update(&chunk);
        let len = chunk.len() as u64;
        downloaded += len;
        bytes_since_emit += len;

        if bytes_since_emit >= PROGRESS_EMIT_INTERVAL_BYTES {
            bytes_since_emit = 0;
            let _ = app.emit(
                "android-update-progress",
                AndroidUpdateProgress { downloaded, total },
            );
        }
    }

    if let Err(e) = file.flush().await {
        let _ = tokio::fs::remove_file(&apk_path).await;
        return Err(format!("Failed to flush APK file: {e}"));
    }
    drop(file);

    let _ = app.emit(
        "android-update-progress",
        AndroidUpdateProgress {
            downloaded,
            total: total.or(Some(downloaded)),
        },
    );

    if let Some(expected) = expected_sha256
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let digest = hasher.finalize();
        let actual_hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        if actual_hex != expected.to_ascii_lowercase() {
            let _ = tokio::fs::remove_file(&apk_path).await;
            return Err(format!(
                "APK SHA-256 verification failed (expected {expected}, got {actual_hex})"
            ));
        }
    }

    apk_path
        .to_str()
        .map(ToOwned::to_owned)
        .ok_or_else(|| "Downloaded APK path is not valid UTF-8".to_string())
}
