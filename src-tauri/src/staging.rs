//! Folder staging for transports that can only send files.
//!
//! OpenDrop's own P2P protocol understands folders, but Android Quick Share
//! only accepts a flat list of payloads. Rather than teach every transport
//! about directories, the UI stages a folder by packing it into a temporary
//! `<FolderName>.zip` and sends that file instead.
//!
//! The registry below is deliberately small: only archives created by
//! [`prepare`] are ever deleted, so a user file that happens to live in the
//! temp directory can never be removed by a cleanup call.

use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use anyhow::{Context, Result};
use walkdir::WalkDir;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::models::PreparedStagedPath;

/// One temp archive and the two things that can keep it alive: the staging
/// tray (`staging`) and in-flight transfers (`active`).
#[derive(Debug, Clone, Copy, Default)]
struct ArchiveEntry {
    staging: bool,
    active: usize,
}

fn registry() -> &'static Mutex<HashMap<PathBuf, ArchiveEntry>> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, ArchiveEntry>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_registry() -> std::sync::MutexGuard<'static, HashMap<PathBuf, ArchiveEntry>> {
    // A poisoned registry must not make staging unusable; the worst outcome is
    // leaking one temp archive, never deleting a user file.
    registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Turn a mixed file/folder selection into sendable file paths.
///
/// Regular files pass through unchanged. Directories become a temporary ZIP
/// under `base_dir` that keeps the folder name as its top-level entry.
pub fn prepare(paths: Vec<String>, base_dir: &Path) -> Result<Vec<PreparedStagedPath>> {
    let mut prepared = Vec::with_capacity(paths.len());
    let mut created = Vec::new();

    let result: Result<()> = (|| {
        for raw in paths {
            let path = PathBuf::from(&raw);
            let metadata =
                fs::metadata(&path).with_context(|| format!("reading {}", path.display()))?;

            if metadata.is_dir() {
                let folder_name = display_name(&path);
                fs::create_dir_all(base_dir)
                    .with_context(|| format!("creating {}", base_dir.display()))?;
                let archive = base_dir.join(format!(
                    "{}-{}.zip",
                    sanitize_component(&folder_name),
                    uuid::Uuid::new_v4()
                ));
                zip_directory(&path, &archive)?;
                let size = fs::metadata(&archive)
                    .with_context(|| format!("measuring {}", archive.display()))?
                    .len();
                lock_registry().insert(
                    archive.clone(),
                    ArchiveEntry {
                        staging: true,
                        active: 0,
                    },
                );
                created.push(archive.clone());
                prepared.push(PreparedStagedPath {
                    path: archive.to_string_lossy().into_owned(),
                    name: format!("{folder_name}.zip"),
                    size,
                    is_temp_archive: true,
                });
            } else {
                prepared.push(PreparedStagedPath {
                    path: raw,
                    name: display_name(&path),
                    size: metadata.len(),
                    is_temp_archive: false,
                });
            }
        }
        Ok(())
    })();

    if let Err(err) = result {
        // A failure half-way through must not leave half-packed archives in
        // the temp directory or half-registered entries in the map.
        for archive in created {
            let _ = fs::remove_file(&archive);
            lock_registry().remove(&archive);
        }
        return Err(err);
    }

    Ok(prepared)
}

/// Note that a transfer is reading these staged archives. Mirrors the Android
/// cache ref-counting in `p2p`: non-archive paths are ignored.
pub fn retain(paths: &[String]) {
    let mut registry = lock_registry();
    for raw in paths {
        if let Some(entry) = registry.get_mut(Path::new(raw)) {
            entry.active += 1;
        }
    }
}

/// A transfer finished with these paths; delete each archive once neither a
/// sibling transfer nor the staging tray still needs it.
pub fn release(paths: &[String]) {
    let mut doomed = Vec::new();
    {
        let mut registry = lock_registry();
        for raw in paths {
            if let Some(entry) = registry.get_mut(Path::new(raw)) {
                entry.active = entry.active.saturating_sub(1);
                if !entry.staging && entry.active == 0 {
                    doomed.push(PathBuf::from(raw));
                }
            }
        }
        for path in &doomed {
            registry.remove(path);
        }
    }
    remove_all(&doomed);
}

/// The user removed these items from the staging tray.
pub fn remove(paths: &[String]) {
    let mut doomed = Vec::new();
    {
        let mut registry = lock_registry();
        for raw in paths {
            if let Some(entry) = registry.get_mut(Path::new(raw)) {
                entry.staging = false;
                if entry.active == 0 {
                    doomed.push(PathBuf::from(raw));
                }
            }
        }
        for path in &doomed {
            registry.remove(path);
        }
    }
    remove_all(&doomed);
}

/// Paths that are still registered as live staged archives, used only by
/// tests.
#[cfg(test)]
pub fn is_registered(path: &str) -> bool {
    lock_registry().contains_key(Path::new(path))
}

fn remove_all(paths: &[PathBuf]) {
    for path in paths {
        if let Err(err) = fs::remove_file(path) {
            eprintln!(
                "opendrop: could not remove staged archive {}: {err}",
                path.display()
            );
        }
    }
}

fn display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Folder")
        .to_string()
}

/// Replace characters that would escape the archive file name and apply the
/// same cross-platform rules as the receive paths.
fn sanitize_component(name: &str) -> String {
    crate::file_names::sanitize_component(name).unwrap_or_else(|| "Folder".to_string())
}

fn zip_directory(root: &Path, archive: &Path) -> Result<()> {
    let file =
        fs::File::create(archive).with_context(|| format!("creating {}", archive.display()))?;
    let mut writer = ZipWriter::new(file);
    let root_name = display_name(root);

    for entry in WalkDir::new(root).follow_links(false).sort_by_file_name() {
        let entry = entry.with_context(|| format!("walking {}", root.display()))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .with_context(|| format!("relativising {}", path.display()))?;
        if relative.as_os_str().is_empty() {
            continue;
        }

        let name = format!(
            "{root_name}/{}",
            relative.to_string_lossy().replace('\\', "/")
        );
        let file_type = entry.file_type();
        if file_type.is_symlink() {
            // Following a link could pull an unrelated file into the archive
            // or loop forever; staging is best-effort by design.
            continue;
        }
        if file_type.is_dir() {
            writer
                .add_directory(
                    format!("{name}/"),
                    SimpleFileOptions::default().unix_permissions(0o644),
                )
                .with_context(|| format!("adding directory {}", path.display()))?;
        } else if file_type.is_file() {
            writer
                .start_file(name, zip_file_options(path))
                .with_context(|| format!("adding {}", path.display()))?;
            let mut source =
                fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
            io::copy(&mut source, &mut writer)
                .with_context(|| format!("archiving {}", path.display()))?;
        }
    }

    writer.finish().context("finishing the folder archive")?;
    Ok(())
}

/// Extensions whose contents are already compressed. Re-deflating them burns
/// CPU and delays the offer while saving almost nothing, so they are stored
/// verbatim; everything else uses the fastest deflate level rather than the
/// default level 6, which has a much worse speed/ratio trade-off for a
/// temporary archive that is deleted after one transfer.
fn is_already_compressed(path: &Path) -> bool {
    let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
        return false;
    };
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "jpg"
            | "jpeg"
            | "png"
            | "gif"
            | "webp"
            | "heic"
            | "heif"
            | "avif"
            | "mp4"
            | "m4v"
            | "mov"
            | "mkv"
            | "webm"
            | "avi"
            | "mp3"
            | "m4a"
            | "aac"
            | "ogg"
            | "oga"
            | "opus"
            | "flac"
            | "zip"
            | "gz"
            | "bz2"
            | "xz"
            | "zst"
            | "7z"
            | "rar"
            | "apk"
            | "jar"
            | "docx"
            | "xlsx"
            | "pptx"
            | "pdf"
    )
}

fn zip_file_options(path: &Path) -> SimpleFileOptions {
    let options = SimpleFileOptions::default().unix_permissions(0o644);
    if is_already_compressed(path) {
        options.compression_method(CompressionMethod::Stored)
    } else {
        options
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn prepares_a_folder_and_deletes_it_after_the_last_release() {
        let base =
            std::env::temp_dir().join(format!("opendrop-staging-test-{}", uuid::Uuid::new_v4()));
        let folder = base.join("Trip");
        tokio::fs::create_dir_all(folder.join("Day 1"))
            .await
            .unwrap();
        tokio::fs::write(folder.join("notes.txt"), b"hello")
            .await
            .unwrap();
        tokio::fs::write(folder.join("Day 1").join("photo.jpg"), b"pixels")
            .await
            .unwrap();

        let prepared = prepare(vec![folder.to_string_lossy().into_owned()], &base).unwrap();
        assert_eq!(prepared.len(), 1);
        assert!(prepared[0].is_temp_archive);
        assert_eq!(prepared[0].name, "Trip.zip");
        assert!(Path::new(&prepared[0].path).is_file());
        assert!(is_registered(&prepared[0].path));

        let paths = vec![prepared[0].path.clone()];
        retain(&paths);
        release(&paths);
        // Staging still owns it, so the archive survives the transfer.
        assert!(Path::new(&prepared[0].path).is_file());
        remove(&paths);
        assert!(!Path::new(&prepared[0].path).exists());

        tokio::fs::remove_dir_all(&base).await.ok();
    }

    #[test]
    fn stores_already_compressed_files_and_deflates_text() {
        let base =
            std::env::temp_dir().join(format!("opendrop-staging-test-{}", uuid::Uuid::new_v4()));
        let folder = base.join("Media");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("photo.jpg"), vec![0u8; 1024]).unwrap();
        fs::write(folder.join("notes.txt"), b"hello hello hello hello").unwrap();

        let prepared = prepare(vec![folder.to_string_lossy().into_owned()], &base).unwrap();
        let file = fs::File::open(&prepared[0].path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert_eq!(
            archive.by_name("Media/photo.jpg").unwrap().compression(),
            CompressionMethod::Stored
        );
        assert_eq!(
            archive.by_name("Media/notes.txt").unwrap().compression(),
            CompressionMethod::Deflated
        );

        remove(&[prepared[0].path.clone()]);
        fs::remove_dir_all(&base).ok();
    }
}
