//! A deny-only snapshot of this Windows user's registered recovery directories.
//! No filesystem path or deletion authority is serialized here.
use std::{fs::File, io, path::Path};

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Vaults {
    #[cfg(windows)]
    id: Option<Identity>,
}

pub(crate) enum Directory {
    Vault,
    Open(Vec<File>),
}

impl Vaults {
    pub(crate) fn load() -> io::Result<Self> {
        #[cfg(windows)]
        {
            windows::load()
        }
        #[cfg(not(windows))]
        {
            Ok(Self {})
        }
    }

    pub(crate) fn confirm_current(&self) -> io::Result<()> {
        if Self::load()? == *self {
            return Ok(());
        }
        Err(io::Error::other(
            "Recovery vault registration changed. Start a fresh scan.",
        ))
    }

    /// Keep the checked directory name pinned while callers inspect it. An
    /// empty registry preserves the existing ordinary scan fast path.
    pub(crate) fn directory(&self, path: &Path) -> io::Result<Directory> {
        let pinned = crate::volumes::pin_drive_directory(path)?;
        #[cfg(windows)]
        let pinned = match pinned {
            None if self.id.is_some() => Some(checked_directory(path)?),
            existing => existing,
        };
        #[cfg(windows)]
        if let Some(handle) = pinned.as_ref().filter(|_| self.id.is_some()) {
            if self.id == Some(identity(handle)?) {
                return Ok(Directory::Vault);
            }
        }
        if crate::policy::reserved_vault(path) || crate::policy::held_vault_file(path) {
            return Ok(Directory::Vault);
        }
        Ok(Directory::Open(pinned.into_iter().collect()))
    }
    /// Reacquire and pin every ancestor before opening a queued name. A
    /// substituted parent cannot turn a non-vault name into a vault subtree.
    pub(crate) fn chain(&self, path: &Path) -> io::Result<Directory> {
        #[cfg(windows)]
        if self.id.is_some() {
            let ancestors: Vec<_> = path.ancestors().collect();
            let mut guards = Vec::with_capacity(ancestors.len());
            for ancestor in ancestors.into_iter().rev() {
                match self.directory(ancestor)? {
                    Directory::Vault => return Ok(Directory::Vault),
                    Directory::Open(pinned) => guards.extend(pinned),
                }
            }
            return Ok(Directory::Open(guards));
        }
        self.directory(path)
    }
}

#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::*;

#[cfg(windows)]
pub(crate) type Identity = (u64, [u8; 16]);

#[cfg(windows)]
pub(crate) fn identity(file: &File) -> io::Result<Identity> {
    use std::os::windows::io::AsRawHandle;
    let mut info = FILE_ID_INFO::default();
    // SAFETY: the file handle is live and info has the advertised layout and size.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

#[cfg(windows)]
fn checked_directory(path: &Path) -> io::Result<File> {
    let handle = crate::volumes::directory_handle(path)?;
    let meta = handle.metadata()?;
    if !meta.is_dir() || crate::policy::linked(&meta) {
        return Err(io::Error::other("Unverified recovery directory"));
    }
    Ok(handle)
}

#[cfg(windows)]
mod windows {
    use super::{Identity, Vaults};
    use std::{io, ptr::null_mut};
    use windows_sys::Win32::{Foundation::ERROR_FILE_NOT_FOUND, System::Registry::*};

    // Shared by the ordinary Windows desktop, CLI for legacy exclusions.
    const KEY: *const u16 = windows_sys::w!(r"Software\KLOWZY\StackRinse\RecoveryVaultV1");
    const VALUE: *const u16 = windows_sys::w!("Identity");

    struct Key(HKEY);
    impl Drop for Key {
        fn drop(&mut self) {
            unsafe { RegCloseKey(self.0) };
        }
    }

    pub(super) fn load() -> io::Result<Vaults> {
        load_at(KEY)
    }

    fn load_at(path: *const u16) -> io::Result<Vaults> {
        let mut handle = null_mut();
        // SAFETY: constant NUL-terminated key path and a writable handle slot.
        match unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_QUERY_VALUE, &mut handle) } {
            ERROR_FILE_NOT_FOUND => return Ok(Vaults::default()),
            0 => (),
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
        let key = Key(handle);
        let mut value = [0u8; 24];
        let mut len = 24;
        // SAFETY: key is live and the fixed output buffer matches its supplied size.
        let status = unsafe {
            RegGetValueW(
                key.0,
                std::ptr::null(),
                VALUE,
                RRF_RT_REG_BINARY,
                null_mut(),
                value.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if status != 0 || len != 24 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The enrolled recovery vault identity is missing or invalid",
            ));
        }
        Ok(Vaults {
            id: Some(decode(&value)?),
        })
    }

    pub(super) fn decode(value: &[u8; 24]) -> io::Result<Identity> {
        let volume = u64::from_le_bytes(value[..8].try_into().expect("fixed length"));
        let file = value[8..].try_into().expect("fixed length");
        if volume == 0 || file == [0; 16] {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "The enrolled recovery vault identity is invalid",
            ));
        }
        Ok((volume, file))
    }
}

#[cfg(all(test, windows))]
#[test]
fn registered_identity_excludes_renamed_vault_and_descendants() {
    let fixture = tempfile::tempdir().unwrap();
    let old = fixture.path().join(crate::policy::VAULT_DIRECTORY);
    std::fs::create_dir_all(old.join("nested")).unwrap();
    let id = identity(&crate::volumes::directory_handle(&old).unwrap()).unwrap();
    let vaults = Vaults { id: Some(id) };
    let new = fixture.path().join("renamed");
    std::fs::rename(&old, &new).unwrap();
    assert!(matches!(
        vaults.chain(&new.join("nested")).unwrap(),
        Directory::Vault
    ));
}
