//! Persistent cache mapping unchanged files to their blob hash.
//!
//! Importing a large file reads and hashes every byte before the offer can be
//! sent. Sending the same file again should not pay that cost twice, so this
//! module remembers `path + size + mtime -> BLAKE3 hash` across sends and app
//! restarts. A hit is only used after confirming the blob is still complete in
//! the store, and any miss, parse error or lost file simply falls back to the
//! regular import path.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::UNIX_EPOCH,
};

use anyhow::{Context, Result};
use iroh_blobs::Hash;
use serde::{Deserialize, Serialize};

const CACHE_FILE: &str = "hash-cache.json";
const CACHE_VERSION: u32 = 1;
/// Bound on retained entries so the cache cannot grow without limit on a phone.
const CACHE_LIMIT: usize = 2048;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct CacheEntry {
    size: u64,
    mtime_ns: u64,
    hash: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct CacheFile {
    version: u32,
    entries: HashMap<String, CacheEntry>,
}

pub struct HashCache {
    path: PathBuf,
    entries: Mutex<HashMap<String, CacheEntry>>,
    dirty: AtomicBool,
}

/// Size and mtime fingerprint used to validate a cache entry. A zero mtime
/// means the platform could not supply one and the entry is never cached.
pub fn fingerprint(metadata: &fs::Metadata) -> (u64, u64) {
    let mtime_ns = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0);
    (metadata.len(), mtime_ns)
}

impl HashCache {
    pub fn load(data_dir: &Path) -> Self {
        let path = data_dir.join(CACHE_FILE);
        let entries = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<CacheFile>(&bytes).ok())
            .filter(|file| file.version == CACHE_VERSION)
            .map(|file| file.entries)
            .unwrap_or_default();
        Self {
            path,
            entries: Mutex::new(entries),
            dirty: AtomicBool::new(false),
        }
    }

    pub fn lookup(&self, path: &Path, size: u64, mtime_ns: u64) -> Option<Hash> {
        if mtime_ns == 0 {
            return None;
        }
        let key = path.to_string_lossy();
        let entries = self.entries.lock().ok()?;
        let entry = entries.get(key.as_ref())?;
        if entry.size != size || entry.mtime_ns != mtime_ns {
            return None;
        }
        entry.hash.parse().ok()
    }

    pub fn record(&self, path: &Path, size: u64, mtime_ns: u64, hash: Hash) {
        if mtime_ns == 0 {
            return;
        }
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        let key = path.to_string_lossy().into_owned();
        let entry = CacheEntry {
            size,
            mtime_ns,
            hash: hash.to_hex().to_string(),
        };
        if entries.get(&key) == Some(&entry) {
            return;
        }
        if entries.len() >= CACHE_LIMIT && !entries.contains_key(&key) {
            // Best effort: any eviction only costs one future re-hash.
            if let Some(oldest) = entries.keys().next().cloned() {
                entries.remove(&oldest);
            }
        }
        entries.insert(key, entry);
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// Write the cache to disk if anything changed. Failures are logged and
    /// leave the dirty flag set for a later attempt.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn persist(&self) {
        if let Some((path, bytes)) = self.take_dirty_snapshot()
            && !write_snapshot(&path, &bytes)
        {
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    /// Snapshot any pending changes and write them on a blocking thread so the
    /// async send path does not stall serializing and writing JSON.
    pub async fn persist_async(&self) {
        let Some((path, bytes)) = self.take_dirty_snapshot() else {
            return;
        };
        let ok = tokio::task::spawn_blocking(move || write_snapshot(&path, &bytes))
            .await
            .unwrap_or(false);
        if !ok {
            self.dirty.store(true, Ordering::Relaxed);
        }
    }

    fn take_dirty_snapshot(&self) -> Option<(PathBuf, Vec<u8>)> {
        if !self.dirty.swap(false, Ordering::Relaxed) {
            return None;
        }
        let snapshot = match self.entries.lock() {
            Ok(entries) => entries.clone(),
            Err(_) => {
                self.dirty.store(true, Ordering::Relaxed);
                return None;
            }
        };
        let file = CacheFile {
            version: CACHE_VERSION,
            entries: snapshot,
        };
        let bytes = match serde_json::to_vec(&file) {
            Ok(bytes) => bytes,
            Err(err) => {
                eprintln!("opendrop: could not encode hash cache: {err}");
                self.dirty.store(true, Ordering::Relaxed);
                return None;
            }
        };
        Some((self.path.clone(), bytes))
    }
}

fn write_snapshot(path: &Path, bytes: &[u8]) -> bool {
    let temporary = path.with_extension("json.tmp");
    let result = (|| -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&temporary, bytes).with_context(|| format!("writing {}", temporary.display()))?;
        fs::rename(&temporary, path).with_context(|| format!("publishing {}", path.display()))?;
        Ok(())
    })();
    if let Err(err) = result {
        eprintln!("opendrop: could not persist hash cache: {err:#}");
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("opendrop-hash-cache-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn round_trips_and_invalidates_on_size_or_mtime_change() {
        let dir = temp_dir();
        let cache = HashCache::load(&dir);
        let hash = Hash::new(b"payload");
        assert!(cache.lookup(Path::new("/tmp/a.bin"), 10, 123).is_none());
        cache.record(Path::new("/tmp/a.bin"), 10, 123, hash);
        cache.persist();

        let reloaded = HashCache::load(&dir);
        assert_eq!(
            reloaded.lookup(Path::new("/tmp/a.bin"), 10, 123),
            Some(hash)
        );
        assert!(reloaded.lookup(Path::new("/tmp/a.bin"), 11, 123).is_none());
        assert!(reloaded.lookup(Path::new("/tmp/a.bin"), 10, 124).is_none());
        assert!(reloaded.lookup(Path::new("/tmp/b.bin"), 10, 123).is_none());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_cache_file_is_ignored() {
        let dir = temp_dir();
        fs::write(dir.join(CACHE_FILE), b"not json").unwrap();
        let cache = HashCache::load(&dir);
        assert!(cache.lookup(Path::new("/tmp/a.bin"), 10, 123).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zero_mtime_entries_are_never_cached() {
        let dir = temp_dir();
        let cache = HashCache::load(&dir);
        cache.record(Path::new("/tmp/a.bin"), 10, 0, Hash::new(b"payload"));
        assert!(cache.lookup(Path::new("/tmp/a.bin"), 10, 0).is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
