//! Metadata-only observations. Hard-link identities are scoped to a volume.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Identity(u64, u128);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Boundary(u64);

#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub boundary: Boundary,
    pub identity: Identity,
    pub directory: bool,
    pub length: u64,
    pub link_count: u64,
}

pub(super) fn measurement_root(
    path: &Path,
    vaults: &crate::vaults::Vaults,
) -> io::Result<(PathBuf, Vec<fs::File>)> {
    let guards = super::catalog::safe_directory(path, vaults)?;
    let root = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    return crate::volumes::guid_path(&root)
        .map(|root| (root, guards))
        .ok_or_else(|| io::Error::other("No local volume identity"));
    #[cfg(not(windows))]
    Ok((root, guards))
}

pub(super) struct Directory {
    pub entries: fs::ReadDir,
    // Keeps the descriptor or Windows guard alive during traversal.
    _guard: Option<fs::File>,
}

impl Directory {
    pub fn open(path: &Path, expected: Entry, root: bool) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
            let guard = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(path)?;
            // Keep the reader and every descendant stat/open anchored to the
            // held directory even if the originally named directory moves.
            let pinned = PathBuf::from(format!("/proc/self/fd/{}", guard.as_raw_fd()));
            let current = inspect(&pinned.join("."))?;
            if current.identity != expected.identity || current.boundary != expected.boundary {
                return Err(io::Error::other("Storage directory changed"));
            }
            if root {
                linux_local_storage(&guard)?;
            }
            Ok(Self {
                entries: fs::read_dir(pinned)?,
                _guard: Some(guard),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let guard = crate::volumes::pin_drive_directory(path)?;
            let current = inspect(path)?;
            if current.identity != expected.identity || current.boundary != expected.boundary {
                return Err(io::Error::other("Storage directory changed"));
            }
            #[cfg(target_os = "macos")]
            if root {
                macos_local_storage(path)?;
            }
            let _ = root;
            Ok(Self {
                entries: fs::read_dir(path)?,
                _guard: guard,
            })
        }
    }
}

#[cfg(target_os = "linux")]
fn linux_local_storage(file: &fs::File) -> io::Result<()> {
    use std::{mem::MaybeUninit, os::fd::AsRawFd};
    let mut stat = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: the descriptor is live and stat points to writable statfs storage.
    if unsafe { libc::fstatfs(file.as_raw_fd(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstatfs succeeded and initialized the structure.
    let filesystem_type = unsafe { stat.assume_init().f_type } as u32;
    const NONLOCAL_TYPES: &[u32] = &[
        0x00006969, // NFS
        0x0000517B, // SMB
        0xFF534D42, // CIFS
        0xFE534D42, // SMB2
        0x01021997, // 9P
        0x00C36400, // Ceph
        0x5346414F, // OpenAFS
        0x6B414653, // kAFS
        0x0000564C, // NCP
        0x65735546, // FUSE, potentially remote or provider-managed
    ];
    if NONLOCAL_TYPES.contains(&filesystem_type) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Network and userspace filesystems are outside developer storage measurement",
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn macos_local_storage(path: &Path) -> io::Result<()> {
    use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt};
    let path = CString::new(path.as_os_str().as_bytes())?;
    let mut stat = MaybeUninit::<libc::statfs>::zeroed();
    // SAFETY: the input is a NUL-terminated path and stat points to writable storage.
    if unsafe { libc::statfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: statfs succeeded and initialized the structure.
    let flags = unsafe { stat.assume_init().f_flags };
    if flags & libc::MNT_LOCAL as u32 == 0 {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Network filesystems are outside developer storage measurement",
        ));
    }
    Ok(())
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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn held_directory_survives_path_replacement_without_reading_link_target() {
        let fixture = tempfile::tempdir().unwrap();
        let selected = fixture.path().join("selected");
        let outside = fixture.path().join("outside");
        fs::create_dir(&selected).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(selected.join("package"), b"fixture").unwrap();
        fs::write(outside.join("package"), b"unrelated fixture").unwrap();

        let expected = inspect(&selected).unwrap();
        let mut directory = Directory::open(&selected, expected, true).unwrap();
        fs::rename(&selected, fixture.path().join("original")).unwrap();
        symlink(&outside, &selected).unwrap();
        let entry = directory.entries.next().unwrap().unwrap();
        assert_eq!(inspect(&entry.path()).unwrap().length, 7);
        assert!(Directory::open(&selected, expected, true).is_err());
    }
}
