//! Narrow Win32 path adapters. The shared core stays unsafe-free.
#![cfg(windows)]
mod pe_version;
pub use pe_version::pe_file_version;

use std::{
    fs::File,
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_DISPOSITION_INFO, FileDispositionInfo, GetVolumePathNameW, MoveFileExW,
    SetFileInformationByHandle,
};

/// Move one file or directory on the same volume. Never replace a destination
/// and never silently fall back to copying/deleting across a volume boundary.
pub fn move_path_no_replace(source: &Path, target: &Path) -> io::Result<()> {
    fn wide(path: &Path) -> io::Result<Vec<u16>> {
        // Preserve the spelling of the requested leaf, obtain a verbatim
        // absolute parent for reliable long paths.
        let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "missing path parent or leaf");
        let absolute = path
            .parent()
            .ok_or_else(invalid)?
            .canonicalize()?
            .join(path.file_name().ok_or_else(invalid)?);
        let mut units: Vec<u16> = absolute.as_os_str().encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "embedded NUL in path",
            ));
        }
        units.push(0);
        Ok(units)
    }
    let (source, target) = (wide(source)?, wide(target)?);
    // SAFETY: arrays remain live, valid, NUL-terminated Win32 path strings;
    // flags 0 excludes MOVEFILE_REPLACE_EXISTING and MOVEFILE_COPY_ALLOWED.
    if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Conservative same-volume check for existing directories, including mount
/// points. If Win32 cannot resolve a volume, let the caller choose a verified
/// copy path instead of risking an incorrect no-copy move.
pub fn same_volume(left: &Path, right: &Path) -> io::Result<bool> {
    fn root(path: &Path) -> io::Result<Vec<u16>> {
        let real = path.canonicalize()?;
        let mut wide: Vec<u16> = real.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "embedded NUL in path",
            ));
        }
        wide.push(0);
        let mut output = vec![0u16; 32768];
        // SAFETY: both arrays are live, input is NUL-terminated, and the
        // output pointer is writable for exactly the specified capacity.
        if unsafe { GetVolumePathNameW(wide.as_ptr(), output.as_mut_ptr(), output.len() as u32) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        let length = output
            .iter()
            .position(|&v| v == 0)
            .ok_or_else(|| io::Error::other("unterminated volume root"))?;
        output.truncate(length);
        Ok(output)
    }
    // Compare exact canonical mount roots. A false negative merely takes the
    // slower verified copy path; never equate different mount roots.
    Ok(root(left)? == root(right)?)
}

/// Mark the exact already-open file for deletion, not whichever file currently
/// occupies its path. The caller must hold DELETE access and deny other writes
/// for the life of the handle, and use this only for newly created output.
pub fn discard_created_file(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the caller owns a live file handle and the initialized disposition
    // structure is valid for the specified size. No path is resolved here.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle().cast(),
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Detect path replacement without relying on timestamps or equal bytes.
/// If the filesystem cannot provide an identity, refuse the destructive step.
pub fn same_open_file(left: &File, right: &File) -> io::Result<bool> {
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    fn id(file: &File) -> io::Result<(u32, u32, u32)> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: live owned file handle and initialized writable structure.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.nFileIndexHigh == 0 && info.nFileIndexLow == 0 {
            return Err(io::Error::other("filesystem file identity unavailable"));
        }
        Ok((
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ))
    }
    Ok(id(left)? == id(right)?)
}

/// Explicitly retire the same verified file represented by a read handle,
/// never reopen its path. Caller must retain the original until deletion has
/// been marked and must verify a recoverable destination before retiring it.
pub fn retire_opened_file(file: &File) -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, ReOpenFile},
    };
    // SAFETY: ReOpenFile duplicates access to this same live file object;
    // it cannot resolve a new occupant of a pathname.
    let raw = unsafe {
        ReOpenFile(
            file.as_raw_handle().cast(),
            0x0001_0000,
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            0,
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ReOpenFile returned a fresh owned handle.
    let deletion = unsafe { File::from_raw_handle(raw.cast()) };
    discard_created_file(&deletion)
}

/// Exact Windows file identity and change time from one metadata-only handle.
/// Return an error when the filesystem cannot provide a trustworthy stamp;
/// callers must then use content verification instead of timestamp caching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub bytes: u64,
    pub volume: u32,
    pub identity: u64,
    pub change: i64,
}
pub fn file_stamp(path: &Path) -> io::Result<FileStamp> {
    stamp_impl(path, false)
}
/// A stronger eligibility check for reusing a preview's cryptographic digest.
/// Only local fixed NTFS files with reliable identity/change time qualify.
/// Unknown, network, removable, reparse/placeholder and other files use full hashing.
pub fn local_preview_stamp(path: &Path) -> io::Result<FileStamp> {
    use std::os::windows::fs::MetadataExt;
    use std::{
        os::windows::ffi::OsStrExt,
        path::{Component, Prefix},
    };
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let meta = std::fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.file_attributes() & (0x400 | 0x1000 | 0x4_0000 | 0x40_0000) != 0 {
        return Err(io::Error::other("not an ordinary local preview file"));
    }
    let resolved = path.canonicalize()?;
    let disk = match resolved.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => d,
            _ => return Err(io::Error::other("non-local preview source")),
        },
        _ => return Err(io::Error::other("non-local preview source")),
    };
    let drive = format!("{}:\\", disk as char);
    let wide: Vec<u16> = std::ffi::OsStr::new(&drive)
        .encode_wide()
        .chain(Some(0))
        .collect();
    // SAFETY: null-terminated drive-root string; DRIVE_FIXED == 3.
    if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 {
        return Err(io::Error::other("non-fixed preview source"));
    }
    let stamp = stamp_impl(path, true)?;
    if path.canonicalize()? != resolved {
        return Err(io::Error::other("preview source resolved path changed"));
    }
    Ok(stamp)
}
fn stamp_impl(path: &Path, local_ntfs: bool) -> io::Result<FileStamp> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_BASIC_INFO, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo, GetFileInformationByHandle,
        GetFileInformationByHandleEx,
    };
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)?;
    let mut identity = BY_HANDLE_FILE_INFORMATION::default();
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: both queries use the same live file handle and initialized writable structures.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut identity) } == 0
        || unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle().cast(),
                FileBasicInfo,
                (&mut basic as *mut FILE_BASIC_INFO).cast(),
                std::mem::size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if local_ntfs {
        use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;
        // Reparse point, offline, recall-on-open or recall-on-data-access placeholder.
        if identity.dwFileAttributes & (0x400 | 0x1000 | 0x4_0000 | 0x40_0000) != 0 {
            return Err(io::Error::other(
                "preview source is not an ordinary local file",
            ));
        }
        let mut fs = [0u16; 16];
        // SAFETY: same live handle; optional output buffers are null, fs is writable.
        let ok = unsafe {
            GetVolumeInformationByHandleW(
                file.as_raw_handle().cast(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        };
        if ok == 0 || fs[..5] != [78, 84, 70, 83, 0] {
            return Err(io::Error::other(
                "preview source filesystem is not verified NTFS",
            ));
        }
    }
    let id = (u64::from(identity.nFileIndexHigh) << 32) | u64::from(identity.nFileIndexLow);
    if id == 0 || basic.ChangeTime <= 0 {
        return Err(io::Error::other(
            "reliable file change identity unavailable",
        ));
    }
    Ok(FileStamp {
        bytes: (u64::from(identity.nFileSizeHigh) << 32) | u64::from(identity.nFileSizeLow),
        volume: identity.dwVolumeSerialNumber,
        identity: id,
        change: basic.ChangeTime,
    })
}
