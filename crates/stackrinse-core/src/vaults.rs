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
        if crate::policy::reserved_vault(path)? {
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

    // Shared by the ordinary Windows desktop, CLI and qualified native writer.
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

    #[cfg(test)]
    struct DisposableKey {
        path: Vec<u16>,
        _temp: tempfile::TempDir,
    }

    #[cfg(test)]
    impl DisposableKey {
        fn new() -> Self {
            use std::{ffi::OsString, os::windows::ffi::OsStrExt};
            let temp = tempfile::tempdir().unwrap();
            let mut path = OsString::from(r"Software\StackRinse-Disposable-Test-");
            path.push(temp.path().file_name().unwrap());
            Self {
                path: path.encode_wide().chain([0]).collect(),
                _temp: temp,
            }
        }
    }

    #[cfg(test)]
    impl Drop for DisposableKey {
        fn drop(&mut self) {
            unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, self.path.as_ptr()) };
        }
    }

    #[cfg(test)]
    #[test]
    fn missing_or_corrupt_identity_in_an_existing_key_fails_closed() {
        let disposable = DisposableKey::new();
        let path = disposable.path.as_ptr();
        assert!(load_at(path).unwrap().id.is_none());
        let mut handle = null_mut();
        assert_eq!(
            unsafe { RegCreateKeyW(HKEY_CURRENT_USER, path, &mut handle) },
            0
        );
        let key = Key(handle);
        assert!(load_at(path).is_err());
        let wrong = [42u8; 23];
        assert_eq!(
            unsafe {
                RegSetValueExW(
                    key.0,
                    VALUE,
                    0,
                    REG_BINARY,
                    wrong.as_ptr(),
                    wrong.len() as u32,
                )
            },
            0
        );
        assert!(load_at(path).is_err());
        assert!(register_at(path, (5, [4; 16])).is_err());
        assert!(load_at(path).is_err());
    }

    #[cfg(test)]
    #[test]
    fn concurrent_first_registration_cannot_replace_the_winner() {
        let disposable = DisposableKey::new();
        let first = (7, [3; 16]);
        let second = (8, [2; 16]);
        let barrier = std::sync::Barrier::new(2);
        let (one, two) = std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                barrier.wait();
                register_at(disposable.path.as_ptr(), first)
            });
            barrier.wait();
            let two = register_at(disposable.path.as_ptr(), second);
            (one.join().unwrap(), two)
        });
        assert_ne!(one.is_ok(), two.is_ok());
        let winner = if one.is_ok() { first } else { second };
        assert_eq!(load_at(disposable.path.as_ptr()).unwrap().id, Some(winner));
        assert!(register_at(disposable.path.as_ptr(), winner).is_ok());
    }

    #[cfg(feature = "managed-qualification")]
    pub(super) fn register(id: Identity) -> io::Result<()> {
        register_at(KEY, id)
    }

    #[cfg(any(test, feature = "managed-qualification"))]
    fn register_at(path: *const u16, id: Identity) -> io::Result<()> {
        let mut value = [0u8; 24];
        value[..8].copy_from_slice(&id.0.to_le_bytes());
        value[8..].copy_from_slice(&id.1);
        decode(&value)?;
        let mut handle = null_mut();
        let mut disposition = 0;
        // SAFETY: path is NUL-terminated, optional inputs are null, and output slots are live.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path,
                0,
                null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                std::ptr::null(),
                &mut handle,
                &mut disposition,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let key = Key(handle);
        match disposition {
            REG_CREATED_NEW_KEY => {
                // Only the atomic key creator may set the value.
                let status = unsafe {
                    RegSetValueExW(
                        key.0,
                        VALUE,
                        0,
                        REG_BINARY,
                        value.as_ptr(),
                        value.len() as u32,
                    )
                };
                if status != 0 {
                    return Err(io::Error::from_raw_os_error(status as i32));
                }
            }
            REG_OPENED_EXISTING_KEY if load_at(path)?.id == Some(id) => (),
            _ => {
                return Err(io::Error::other(
                    "This qualification supports one registered vault per Windows user",
                ))
            }
        }
        let status = unsafe { RegFlushKey(key.0) };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        if load_at(path)?.id != Some(id) {
            return Err(io::Error::other(
                "Could not verify the committed recovery vault identity",
            ));
        }
        Ok(())
    }
}

#[cfg(all(windows, feature = "managed-qualification"))]
impl Vaults {
    pub(crate) fn registered(id: Identity) -> io::Result<bool> {
        Ok(Self::load()?.id == Some(id))
    }
}

#[cfg(all(windows, feature = "managed-qualification"))]
pub(crate) fn register_disposable_vault(handle: &File) -> io::Result<()> {
    windows::register(identity(handle)?)
}

#[cfg(all(test, windows))]
impl Vaults {
    pub(crate) fn fixture(path: &Path) -> Self {
        let held = crate::volumes::directory_handle(path).unwrap();
        let (volume, file) = identity(&held).unwrap();
        let mut value = [0u8; 24];
        value[..8].copy_from_slice(&volume.to_le_bytes());
        value[8..].copy_from_slice(&file);
        Self {
            id: Some(windows::decode(&value).unwrap()),
        }
    }
}
