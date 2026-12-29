//! Fast export of a received blob to the download directory.
//!
//! The blob store already has an authenticated copy of every received byte.
//! Copying that file a second time into Downloads doubles disk I/O and delays
//! "completed" on large transfers. Where the operating system supports
//! copy-on-write clones or in-kernel copies, this module moves the bytes without
//! a second user-space read/write pass.
//!
//! Every failure is non-fatal: the caller falls back to the normal blob-store
//! export. A path that does not exist, a different filesystem, or an old kernel
//! simply takes the fallback.

#[cfg(any(target_os = "linux", target_os = "android"))]
use std::io;
use std::path::{Path, PathBuf};

/// Copy `source` to `destination`. Returns `true` when the destination is now a
/// complete copy. On `false`, the destination is removed and the caller must
/// use the regular export path.
pub fn fast_export(source: &Path, destination: &Path) -> bool {
    if !source.is_file() {
        return false;
    }
    // clonefile refuses an existing destination; remove any half-written part
    // left by an earlier attempt first.
    let _ = std::fs::remove_file(destination);

    let copied = clone_file(source, destination);
    if copied
        && destination
            .metadata()
            .map(|meta| meta.is_file())
            .unwrap_or(false)
    {
        return true;
    }
    let _ = std::fs::remove_file(destination);
    false
}

/// Path of a blob's data file inside the filesystem store.
pub fn blob_data_path(blob_data_dir: &Path, hash: &str) -> PathBuf {
    blob_data_dir.join(format!("{hash}.data"))
}

#[cfg(target_os = "macos")]
fn clone_file(source: &Path, destination: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let Ok(source_c) = CString::new(source.as_os_str().as_bytes()) else {
        return false;
    };
    let Ok(destination_c) = CString::new(destination.as_os_str().as_bytes()) else {
        return false;
    };
    let result = unsafe { libc::clonefile(source_c.as_ptr(), destination_c.as_ptr(), 0) };
    if result == 0 {
        return true;
    }
    // APFS clones are instant. On a filesystem without clone support, a
    // kernel-assisted copy is still better than falling back immediately.
    std::fs::copy(source, destination).is_ok()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn clone_file(source: &Path, destination: &Path) -> bool {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    // FICLONE = _IOW(0x94, 9, int). Same value on Linux and Android.
    const FICLONE_REQUEST: libc::c_ulong = 0x4004_9409;

    let Ok(source_file) = std::fs::File::open(source) else {
        return false;
    };
    let Ok(destination_file) = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(destination)
    else {
        return false;
    };

    let reflink = unsafe {
        libc::ioctl(
            destination_file.as_raw_fd(),
            FICLONE_REQUEST as _,
            source_file.as_raw_fd(),
        )
    };
    if reflink == 0 {
        return true;
    }

    // FICLONE is unsupported on f2fs/ext4. `copy_file_range` still performs the
    // copy in the kernel and avoids bouncing every byte through user space.
    let _ = std::fs::remove_file(destination);
    if copy_file_range(source, destination).is_ok() {
        return true;
    }
    false
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn copy_file_range(source: &Path, destination: &Path) -> io::Result<()> {
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;

    let source_file = std::fs::File::open(source)?;
    let destination_file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(destination)?;
    let mut remaining = source_file.metadata()?.len();
    while remaining > 0 {
        let copied = copy_file_range_once(
            source_file.as_raw_fd(),
            destination_file.as_raw_fd(),
            remaining as usize,
        );
        if copied < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            let _ = std::fs::remove_file(destination);
            return Err(err);
        }
        if copied == 0 {
            let _ = std::fs::remove_file(destination);
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "copy_file_range made no progress",
            ));
        }
        remaining -= copied as u64;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn copy_file_range_once(
    src_fd: std::os::unix::io::RawFd,
    dst_fd: std::os::unix::io::RawFd,
    len: usize,
) -> isize {
    unsafe {
        libc::copy_file_range(
            src_fd,
            std::ptr::null_mut(),
            dst_fd,
            std::ptr::null_mut(),
            len,
            0,
        )
    }
}

// Android's libc binding does not declare `copy_file_range`, so call the
// kernel entry point directly with the generic syscall wrapper.
#[cfg(target_os = "android")]
fn copy_file_range_once(
    src_fd: std::os::unix::io::RawFd,
    dst_fd: std::os::unix::io::RawFd,
    len: usize,
) -> isize {
    unsafe {
        libc::syscall(
            libc::SYS_copy_file_range,
            src_fd,
            std::ptr::null_mut::<libc::c_void>(),
            dst_fd,
            std::ptr::null_mut::<libc::c_void>(),
            len,
            0,
        ) as isize
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
fn clone_file(_source: &Path, _destination: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fast_export_is_complete_or_leaves_nothing_behind() {
        let dir =
            std::env::temp_dir().join(format!("opendrop-fast-export-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("source.data");
        let destination = dir.join("copy.bin");
        let payload: Vec<u8> = (0..(1024 * 1024 + 17)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &payload).unwrap();

        let copied = fast_export(&source, &destination);
        if copied {
            assert_eq!(std::fs::read(&destination).unwrap(), payload);
        } else {
            assert!(!destination.exists());
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
