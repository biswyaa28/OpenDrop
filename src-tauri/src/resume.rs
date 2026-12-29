//! Resumable receive state for interrupted P2P transfers.
//!
//! A transfer's payload lives in the iroh blob store while it is in flight, so
//! QUIC can already ask the sender for only the ranges the store is missing.
//! What the store cannot do on its own is survive a *new* offer for the same
//! selection: it has no user-facing file names, no acknowledgement offset and
//! no way to tell an identical transfer from an unrelated one.
//!
//! This module supplies that missing layer. Every receiving transfer owns:
//!
//! * one `<filename>.opendrop.part` per incoming file, written next to where
//!   the final file will land;
//! * a small `.opendrop-<key>.meta` sidecar in the download directory holding
//!   the deterministic resume key, manifest, total size and last acknowledged
//!   offset.
//!
//! The key is BLAKE3 over the sender endpoint and the ordered manifest
//! (`relative_path`, `size`), so the same files offered again by the same peer
//! produce the same key and can resume without a second approval sheet. The
//! sidecar is written atomically (temporary file + rename) so a power cut
//! cannot leave half a JSON document behind.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use walkdir::WalkDir;

use crate::models::{PartialCleanup, TransferItem};

/// Suffix appended to the final file name while its bytes are incomplete.
pub const PART_SUFFIX: &str = ".opendrop.part";
/// Version of the sidecar schema. Bump when the meaning of a field changes.
const META_VERSION: u32 = 1;
/// Read size used while verifies walk a large received file.
const VERIFY_CHUNK: usize = 256 * 1024;

/// On-disk resume state for one receive.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResumeMeta {
    pub version: u32,
    /// Deterministic identity derived from sender + manifest.
    pub resume_key: String,
    /// The transfer id of the offer that created (or last touched) this state.
    pub transfer_id: String,
    pub sender_id: String,
    pub total_size: u64,
    /// Highest byte count the receiver has durably acknowledged. This drives
    /// the progress shown while a retry re-establishes the transport.
    pub last_acknowledged_offset: u64,
    /// Manifest the sidecar belongs to. A changed selection never resumes.
    pub items: Vec<TransferItem>,
    /// BLAKE3 digest of the authenticated collection (the ticket hash), so the
    /// resume state can be tied to the exact bytes that were offered.
    #[serde(default)]
    pub collection_hash: String,
    pub created_at: u64,
    pub updated_at: u64,
}

/// A stable key for "the same transfer". Path and size are what the user chose;
/// the sender id keeps two devices offering an identically named file apart.
pub fn resume_key(sender_id: &str, items: &[TransferItem]) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(sender_id.as_bytes());
    hasher.update(&[0]);
    for item in items {
        hasher.update(item.relative_path.as_bytes());
        hasher.update(&[0]);
        hasher.update(&item.size.to_le_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

/// `<final-file>.opendrop.part`, keeping the original extension visible.
pub fn part_path(final_path: &Path) -> PathBuf {
    let mut name = final_path
        .file_name()
        .map(|value| value.to_os_string())
        .unwrap_or_default();
    name.push(PART_SUFFIX);
    final_path.with_file_name(name)
}

/// The shape [`resume_key`] produces: exactly 64 lowercase hex characters.
///
/// The key is interpolated into a sidecar *file name*, so it must never contain
/// a path separator, a `..` component or anything else a peer could use to
/// escape the download directory. Every entry point that turns a key into a
/// path validates first; a malformed key is a hard error, not a debug assert.
pub fn validate_resume_key(resume_key: &str) -> Result<()> {
    let valid = resume_key.len() == 64
        && resume_key
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if valid {
        return Ok(());
    }
    Err(anyhow!("invalid resume key"))
}

/// The hidden sidecar for a resume key. One sidecar covers the whole transfer.
pub fn meta_path(destination: &Path, resume_key: &str) -> Result<PathBuf> {
    validate_resume_key(resume_key)?;
    Ok(destination.join(format!(".opendrop-{resume_key}.meta")))
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// Load a sidecar and require it to describe exactly `items`. A corrupt,
/// incomplete or stale file is treated as absent instead of failing a transfer.
pub async fn load_meta(
    destination: &Path,
    resume_key: &str,
    items: &[TransferItem],
) -> Option<ResumeMeta> {
    let path = meta_path(destination, resume_key).ok()?;
    let bytes = tokio::fs::read(&path).await.ok()?;
    let meta: ResumeMeta = serde_json::from_slice(&bytes).ok()?;
    if meta.version != META_VERSION || meta.resume_key != resume_key || meta.items != items {
        return None;
    }
    Some(meta)
}

/// Write the sidecar through a temporary file in the same directory, then
/// rename it over the old copy. Readers see either the previous complete JSON
/// or the new complete JSON, never a truncated one.
///
/// Kept compact and without an fsync on purpose: this is written once a second
/// during a download and once per file, and the `.part` files on disk are the
/// source of truth for resume. A power cut that loses the latest sidecar costs
/// at most a repeat approval prompt, never data integrity — while a fsync per
/// file turned a many-file transfer into hundreds of blocking disk flushes.
pub async fn save_meta(destination: &Path, meta: &ResumeMeta) -> Result<()> {
    tokio::fs::create_dir_all(destination)
        .await
        .with_context(|| format!("creating {}", destination.display()))?;
    let path = meta_path(destination, &meta.resume_key)?;
    let temporary = path.with_file_name(format!(
        ".{}.tmp",
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "opendrop.meta".into())
    ));

    let mut updated = meta.clone();
    updated.updated_at = now_millis();
    let bytes = serde_json::to_vec(&updated)?;
    let mut file = tokio::fs::File::create(&temporary)
        .await
        .with_context(|| format!("creating {}", temporary.display()))?;
    file.write_all(&bytes).await?;
    file.flush().await?;
    drop(file);
    tokio::fs::rename(&temporary, &path)
        .await
        .with_context(|| format!("publishing {}", path.display()))?;
    Ok(())
}

/// The `.part` path for one manifest item under `destination`.
pub fn part_path_for_item(destination: &Path, relative_path: &str) -> PathBuf {
    part_path(&destination.join(safe_item_path(relative_path)))
}

/// Total number of bytes already durable in `.part` files for this manifest.
///
/// A part larger than its manifest entry is ignored: the user may have edited
/// the source between attempts, and resuming from the wrong offset would be
/// worse than starting that file again.
pub fn part_offset(destination: &Path, items: &[TransferItem]) -> u64 {
    let mut done = 0u64;
    for item in items {
        let path = part_path_for_item(destination, &item.relative_path);
        if let Ok(metadata) = std::fs::metadata(&path)
            && metadata.is_file()
            && metadata.len() <= item.size
        {
            done = done.saturating_add(metadata.len());
        }
    }
    done
}

/// Locate leftover `.opendrop.part` files and resume sidecars under a folder.
pub struct PartialScan {
    pub files: usize,
    pub bytes: u64,
    paths: Vec<PathBuf>,
}

/// True for a sidecar name of the exact shape this module writes.
fn is_meta_file_name(name: &str) -> bool {
    let Some(key) = name
        .strip_prefix(".opendrop-")
        .and_then(|rest| rest.strip_suffix(".meta"))
    else {
        return false;
    };
    validate_resume_key(key).is_ok()
}

fn is_partial_artifact(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    name.ends_with(PART_SUFFIX) || is_meta_file_name(name)
}

/// Walk `destination` for partial transfer artifacts. Unreadable entries are
/// skipped rather than failing the scan; symlinks are never followed.
pub fn scan_partials(destination: &Path) -> PartialScan {
    let mut files = 0usize;
    let mut bytes = 0u64;
    let mut paths = Vec::new();

    for entry in WalkDir::new(destination)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.into_path();
        if !is_partial_artifact(&path) {
            continue;
        }
        let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        files += 1;
        bytes = bytes.saturating_add(size);
        paths.push(path);
    }

    PartialScan {
        files,
        bytes,
        paths,
    }
}

/// Delete leftover partial artifacts except paths in `protected` (used for
/// transfers that are still running and must keep their resume state).
pub fn cleanup_partials(destination: &Path, protected: &HashSet<PathBuf>) -> PartialCleanup {
    let scan = scan_partials(destination);
    let mut files = 0usize;
    let mut bytes = 0u64;
    for path in scan.paths {
        if protected.contains(&path) {
            continue;
        }
        let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        match std::fs::remove_file(&path) {
            Ok(()) => {
                files += 1;
                bytes = bytes.saturating_add(size);
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => eprintln!(
                "opendrop: could not remove partial file {}: {err}",
                path.display()
            ),
        }
    }
    PartialCleanup { files, bytes }
}

/// Rebuild a safe relative path from the manifest. The offer is authenticated
/// by the time this is called, but keeping the guard here prevents a sidecar
/// helper from ever becoming a path-traversal primitive.
fn safe_item_path(relative: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for component in relative.replace('\\', "/").split('/') {
        if component.is_empty() || component == "." || component == ".." {
            continue;
        }
        path.push(component);
    }
    path
}

/// Whether a part file can be reused as-is: exact size and BLAKE3 digest.
pub async fn part_is_complete(path: &Path, expected_size: u64, expected_hash: &str) -> bool {
    let Ok(metadata) = tokio::fs::metadata(path).await else {
        return false;
    };
    if !metadata.is_file() || metadata.len() != expected_size {
        return false;
    }
    match blake3_file(path).await {
        Ok(hash) => hash.eq_ignore_ascii_case(expected_hash),
        Err(_) => false,
    }
}

/// BLAKE3 hex digest of a file, read in bounded chunks on a blocking thread so
/// every chunk does not pay a `tokio::fs` blocking-pool round trip.
pub async fn blake3_file(path: &Path) -> Result<String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || blake3_file_sync(&path))
        .await
        .context("hashing task failed")?
}

fn blake3_file_sync(path: &Path) -> Result<String> {
    use std::io::Read;

    let mut file =
        std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0u8; VERIFY_CHUNK];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Remove a transfer's sidecar and every part file it owns. Called when the
/// user cancels explicitly, or after a completed transfer has atomically
/// promoted its parts to final names.
pub async fn cleanup(destination: &Path, resume_key: &str, items: &[TransferItem]) -> Result<()> {
    remove_if_exists(&meta_path(destination, resume_key)?).await?;
    for item in items {
        let part = part_path(&destination.join(safe_item_path(&item.relative_path)));
        remove_if_exists(&part).await?;
    }
    Ok(())
}

/// Best-effort cleanup used on cancellation paths where an I/O error must not
/// turn a successful abort into a user-visible failure.
pub async fn cleanup_best_effort(destination: &Path, resume_key: &str, items: &[TransferItem]) {
    if let Err(err) = cleanup(destination, resume_key, items).await {
        eprintln!("opendrop: could not clear resume state: {err:#}");
    }
}

async fn remove_if_exists(path: &Path) -> Result<()> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(anyhow!(err)).with_context(|| format!("deleting {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<TransferItem> {
        vec![
            TransferItem {
                relative_path: "a.bin".into(),
                size: 10,
            },
            TransferItem {
                relative_path: "folder/b.bin".into(),
                size: 20,
            },
        ]
    }

    #[test]
    fn resume_key_is_deterministic_and_order_sensitive() {
        let first = resume_key("peer", &items());
        assert_eq!(first, resume_key("peer", &items()));
        let mut reversed = items();
        reversed.reverse();
        assert_ne!(first, resume_key("peer", &reversed));
        assert_ne!(first, resume_key("other-peer", &items()));
    }

    #[test]
    fn part_path_keeps_the_original_extension() {
        let path = part_path(Path::new("/tmp/report.pdf"));
        assert_eq!(path, Path::new("/tmp/report.pdf.opendrop.part"));
    }

    #[test]
    fn safe_item_path_drops_traversal_components() {
        assert_eq!(
            safe_item_path("../../etc/passwd"),
            PathBuf::from("etc/passwd")
        );
        assert_eq!(
            safe_item_path("folder\\nested.bin"),
            PathBuf::from("folder/nested.bin")
        );
    }

    #[test]
    fn resume_keys_that_could_escape_the_download_dir_are_rejected() {
        let bad = [
            "../../../tmp/pwn".to_string(),
            "..".to_string(),
            "a/../../b".to_string(),
            String::new(),
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz".to_string(),
            "A".repeat(64),
            format!("{}g", "0".repeat(63)),
        ];
        for key in &bad {
            assert!(
                validate_resume_key(key).is_err(),
                "accepted malformed key {key:?}"
            );
            assert!(meta_path(Path::new("/tmp/dl"), key).is_err());
        }

        // The honest shape, produced by `resume_key`, is accepted.
        let honest = resume_key("peer", &items());
        assert_eq!(honest.len(), 64);
        validate_resume_key(&honest).unwrap();
        let path = meta_path(Path::new("/tmp/dl"), &honest).unwrap();
        assert_eq!(path.parent(), Some(Path::new("/tmp/dl")));
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("opendrop-resume-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn meta(key: &str, items: Vec<TransferItem>) -> ResumeMeta {
        ResumeMeta {
            version: META_VERSION,
            resume_key: key.into(),
            transfer_id: "transfer".into(),
            sender_id: "peer".into(),
            total_size: items.iter().map(|item| item.size).sum(),
            last_acknowledged_offset: 0,
            items,
            collection_hash: "abc".into(),
            created_at: 1,
            updated_at: 1,
        }
    }

    #[tokio::test]
    async fn meta_round_trips_and_rejects_a_changed_manifest() {
        let dir = temp_dir();
        let key = resume_key("peer", &items());
        let state = meta(&key, items());
        save_meta(&dir, &state).await.unwrap();

        let loaded = load_meta(&dir, &key, &items()).await.expect("round trip");
        assert_eq!(loaded.items, items());
        assert_eq!(loaded.collection_hash, "abc");

        let mut changed = items();
        changed[0].size += 1;
        assert!(load_meta(&dir, &key, &changed).await.is_none());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn partial_scan_and_cleanup_skip_protected_and_foreign_files() {
        let dir = temp_dir();
        let live_meta = meta_path(&dir, &"0".repeat(64)).unwrap();
        let stale_meta = dir.join(format!(".opendrop-{}.meta", "1".repeat(64)));
        let live_part = part_path_for_item(&dir, "a.bin");
        let stale_part = part_path_for_item(&dir, "folder/b.bin");
        std::fs::create_dir_all(stale_part.parent().unwrap()).unwrap();
        std::fs::write(&stale_meta, b"meta").unwrap();
        std::fs::write(&live_meta, b"live meta").unwrap();
        std::fs::write(&live_part, b"live part").unwrap();
        std::fs::write(&stale_part, b"stale part").unwrap();
        // Unrelated hidden files and folders must never be counted.
        std::fs::write(dir.join("notes.txt"), b"keep").unwrap();
        std::fs::write(dir.join(".opendrop-not-a-key.meta"), b"keep").unwrap();

        let scan = scan_partials(&dir);
        assert_eq!(scan.files, 4);
        assert_eq!(scan.bytes, 4 + 9 + 9 + 10);

        let protected = HashSet::from([live_meta.clone(), live_part.clone()]);
        let cleaned = cleanup_partials(&dir, &protected);
        assert_eq!(cleaned.files, 2);
        assert_eq!(cleaned.bytes, 4 + 10);
        assert!(live_meta.exists());
        assert!(live_part.exists());
        assert!(!stale_meta.exists());
        assert!(!stale_part.exists());
        assert!(dir.join("notes.txt").exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn part_offset_and_cleanup_ignore_oversized_and_foreign_files() {
        let dir = temp_dir();
        let items = items();
        let expected = part_path(&dir.join("a.bin"));
        std::fs::write(&expected, vec![0u8; 10]).unwrap();
        // A part larger than the manifest entry must not count as resumable.
        let oversized = part_path(&dir.join("folder/b.bin"));
        std::fs::create_dir_all(oversized.parent().unwrap()).unwrap();
        std::fs::write(&oversized, vec![0u8; 99]).unwrap();

        assert_eq!(part_offset(&dir, &items), 10);

        let key = resume_key("peer", &items);
        save_meta(&dir, &meta(&key, items.clone())).await.unwrap();
        cleanup(&dir, &key, &items).await.unwrap();
        assert!(!expected.exists());
        assert!(!meta_path(&dir, &key).unwrap().exists());
        // The oversized part is stale for this manifest, so cleanup removes it.
        assert!(!oversized.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
