//! A deny-only snapshot of this Windows user's registered recovery directories.
//! No filesystem path or deletion authority is serialized here.
use std::{fs::File, io, path::Path};

#[derive(Default)]
pub(crate) struct Vaults {
    #[cfg(windows)]
    ids: Vec<Identity>,
}

pub(crate) enum Directory {
    Vault,
    Open(Option<File>),
}

impl Vaults {
    pub(crate) fn load() -> io::Result<Self> {
        #[cfg(windows)]
        {
            Self::load_at(&registry_home()?)
        }
        #[cfg(not(windows))]
        {
            Ok(Self {})
        }
    }

    /// Keep the checked directory name pinned while callers inspect it. An
    /// empty registry preserves the existing ordinary scan fast path.
    pub(crate) fn directory(&self, path: &Path) -> io::Result<Directory> {
        let pinned = crate::volumes::pin_drive_directory(path)?;
        #[cfg(windows)]
        let pinned = match pinned {
            None if !self.ids.is_empty() => Some(checked_directory(path)?),
            existing => existing,
        };
        #[cfg(windows)]
        if let Some(handle) = pinned.as_ref().filter(|_| !self.ids.is_empty()) {
            if self.ids.contains(&identity(handle)?) {
                return Ok(Directory::Vault);
            }
        }
        if crate::policy::reserved_vault(path)? {
            return Ok(Directory::Vault);
        }
        Ok(Directory::Open(pinned))
    }
}

#[cfg(windows)]
use {
    std::{fs, path::PathBuf},
    windows_sys::Win32::Storage::FileSystem::*,
};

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
        return Err(invalid());
    }
    Ok(handle)
}

#[cfg(windows)]
fn registry_home() -> io::Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath},
    };
    let mut path = std::ptr::null_mut();
    // SAFETY: the known folder GUID and out pointer are valid. The returned
    // string belongs to the COM allocator and is copied before freeing it.
    let result =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, std::ptr::null_mut(), &mut path) };
    let mut directory = None;
    if !path.is_null() {
        if result >= 0 {
            let len = (0..32768).find(|&index| unsafe { *path.add(index) } == 0);
            directory = len.map(|len| {
                PathBuf::from(OsString::from_wide(unsafe {
                    std::slice::from_raw_parts(path, len)
                }))
            });
        }
        unsafe { CoTaskMemFree(path.cast()) };
    }
    directory
        .filter(|p| p.is_absolute())
        .map(|p| p.join("dev.klowzy.stackrinse"))
        .ok_or_else(|| io::Error::other("Could not locate the Windows recovery registry"))
}

#[cfg(windows)]
const STAMP: &str = "recovery-vaults-enrolled-v1";
#[cfg(windows)]
const RECORDS: &str = "recovery-vaults-v1";
#[cfg(windows)]
const LIMIT: usize = 64;

#[cfg(windows)]
fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "The registered recovery vault index is missing or invalid",
    )
}

#[cfg(windows)]
fn marker(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() == 0 && !crate::policy::linked(&meta) => Ok(true),
        Ok(_) => Err(invalid()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn decode(name: &str) -> Option<Identity> {
    let (volume, file) = name.split_once('-')?;
    if volume.len() != 16
        || file.len() != 32
        || !volume
            .bytes()
            .chain(file.bytes())
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let volume = u64::from_str_radix(volume, 16).ok()?;
    let mut id = [0u8; 16];
    for (index, byte) in id.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&file[index * 2..index * 2 + 2], 16).ok()?;
    }
    (volume != 0 && id != [0; 16]).then_some((volume, id))
}

#[cfg(windows)]
impl Vaults {
    pub(crate) fn load_at(home: &Path) -> io::Result<Self> {
        let _home = match checked_directory(home) {
            Ok(home) => home,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let stamped = marker(&home.join(STAMP))?;
        let records = home.join(RECORDS);
        let _records = match checked_directory(&records) {
            Ok(records) => records,
            Err(error) if !stamped && error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::default())
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(invalid()),
            Err(error) => return Err(error),
        };
        let mut ids = Vec::new();
        for entry in fs::read_dir(records)? {
            let entry = entry?;
            let id = entry
                .file_name()
                .to_str()
                .and_then(decode)
                .ok_or_else(invalid)?;
            if ids.len() >= LIMIT || ids.contains(&id) || !marker(&entry.path())? {
                return Err(invalid());
            }
            ids.push(id);
        }
        if !stamped || ids.is_empty() {
            return Err(invalid());
        }
        Ok(Self { ids })
    }

    #[cfg(feature = "managed-qualification")]
    pub(crate) fn registered(id: Identity) -> io::Result<bool> {
        Ok(Self::load()?.ids.contains(&id))
    }
}

#[cfg(all(windows, any(feature = "managed-qualification", test)))]
pub(crate) fn register_at(home: &Path, id: Identity) -> io::Result<()> {
    use std::fmt::Write as _;
    let current = Vaults::load_at(home)?;
    if current.ids.contains(&id) {
        return Ok(());
    }
    if current.ids.len() >= LIMIT {
        return Err(invalid());
    }
    match fs::create_dir(home) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error),
    }
    let _home = checked_directory(home)?;
    let create_record = |path: PathBuf| {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)?
            .sync_all()
    };
    let records = home.join(RECORDS);
    if current.ids.is_empty() {
        // Set the independent enrollment flag first. A partial first write
        // stops inventory instead of allowing an empty-policy fallback.
        create_record(home.join(STAMP))?;
        fs::create_dir(&records)?;
    }
    let _records = checked_directory(&records)?;
    let mut name = format!("{:016x}-", id.0);
    for byte in id.1 {
        write!(name, "{byte:02x}").expect("formatting a string cannot fail");
    }
    create_record(records.join(name))?;
    if !Vaults::load_at(home)?.ids.contains(&id) {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(all(windows, feature = "managed-qualification"))]
pub(crate) fn register_disposable_vault(handle: &File) -> io::Result<()> {
    register_at(&registry_home()?, identity(handle)?)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn missing_or_corrupt_registered_index_does_not_become_an_empty_policy() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("appdata");
        assert!(Vaults::load_at(&home).unwrap().ids.is_empty());
        let id = (10, [5; 16]);
        register_at(&home, id).unwrap();
        assert_eq!(Vaults::load_at(&home).unwrap().ids, [id]);
        let record = fs::read_dir(home.join(RECORDS))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        fs::write(&record, b"changed").unwrap();
        assert!(Vaults::load_at(&home).is_err());
        assert!(register_at(&home, (20, [5; 16])).is_err());
        fs::remove_file(record).unwrap();
        fs::remove_dir(home.join(RECORDS)).unwrap();
        assert!(Vaults::load_at(&home).is_err());
    }
}
