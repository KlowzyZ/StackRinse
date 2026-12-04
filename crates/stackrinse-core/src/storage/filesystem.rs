//! Metadata-only observations. Hard-link identities are scoped to a volume.
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Identity(u64, u128);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Boundary(u64);

pub(super) struct Entry {
    pub boundary: Boundary,
    pub identity: Identity,
    pub directory: bool,
    pub length: u64,
    pub link_count: u64,
}

pub(super) fn measurement_root(path: &Path) -> io::Result<PathBuf> {
    super::catalog::safe_directory(path)?;
    let root = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    return crate::volumes::guid_path(&root)
        .ok_or_else(|| io::Error::other("No local volume identity"));
    #[cfg(not(windows))]
    Ok(root)
}

fn outside_scope() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "Filesystem entry outside storage scope",
    )
}

#[cfg(target_os = "linux")]
pub(super) fn inspect(path: &Path) -> io::Result<Entry> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statx>::zeroed();
    const REQUEST: u32 = libc::STATX_TYPE
        | libc::STATX_NLINK
        | libc::STATX_SIZE
        | libc::STATX_INO
        | libc::STATX_MNT_ID;
    // The mask requests the mount ID so Linux bind mounts cannot silently
    // reuse the source device number. No automount or link resolution.
    let result = unsafe {
        libc::statx(
            libc::AT_FDCWD,
            path.as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW | libc::AT_NO_AUTOMOUNT,
            REQUEST,
            stat.as_mut_ptr(),
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    let stat = unsafe { stat.assume_init() };
    if stat.stx_mask & REQUEST != REQUEST {
        return Err(io::Error::other(
            "Incomplete mount or file identity metadata",
        ));
    }
    let kind = u32::from(stat.stx_mode) & libc::S_IFMT;
    if !matches!(kind, libc::S_IFDIR | libc::S_IFREG) {
        return Err(outside_scope());
    }
    let device = (u64::from(stat.stx_dev_major) << 32) | u64::from(stat.stx_dev_minor);
    Ok(Entry {
        boundary: Boundary(stat.stx_mnt_id),
        identity: Identity(device, u128::from(stat.stx_ino)),
        directory: kind == libc::S_IFDIR,
        length: stat.stx_size,
        link_count: u64::from(stat.stx_nlink),
    })
}

#[cfg(all(unix, not(target_os = "linux")))]
pub(super) fn inspect(path: &Path) -> io::Result<Entry> {
    use std::{fs, os::unix::fs::MetadataExt};
    let meta = fs::symlink_metadata(path)?;
    if !(meta.is_dir() || meta.is_file()) || crate::policy::linked(&meta) {
        return Err(outside_scope());
    }
    Ok(Entry {
        boundary: Boundary(meta.dev()),
        identity: Identity(meta.dev(), u128::from(meta.ino())),
        directory: meta.is_dir(),
        length: meta.len(),
        link_count: meta.nlink(),
    })
}

#[cfg(windows)]
pub(super) fn inspect(path: &Path) -> io::Result<Entry> {
    use std::{
        fs,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx,
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_READ_ATTRIBUTES,
    };
    let observed = fs::symlink_metadata(path)?;
    if crate::policy::linked(&observed) || !(observed.is_file() || observed.is_dir()) {
        return Err(outside_scope());
    }
    let file = fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT,
        )
        .open(path)?;
    let meta = file.metadata()?;
    if crate::policy::linked(&meta) || !(meta.is_file() || meta.is_dir()) {
        return Err(outside_scope());
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let serial = u64::from(info.dwVolumeSerialNumber);
    let mut identity = Identity(serial, 0);
    if meta.is_dir() || info.nNumberOfLinks > 1 {
        let mut id = FILE_ID_INFO::default();
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileIdInfo,
                (&raw mut id).cast(),
                std::mem::size_of::<FILE_ID_INFO>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        identity = Identity(
            id.VolumeSerialNumber,
            u128::from_le_bytes(id.FileId.Identifier),
        );
    }
    Ok(Entry {
        boundary: Boundary(serial),
        identity,
        directory: meta.is_dir(),
        length: meta.len(),
        link_count: u64::from(info.nNumberOfLinks),
    })
}
