//! Read-only platform volume inventory. Windows drive letters are presentation,
//! while volume GUID and filesystem serial describe the current volume.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Unknown,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VolumeSelection {
    pub id: String,
    pub root: PathBuf,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    pub root: PathBuf,
    pub aliases: Vec<PathBuf>,
    pub kind: DriveKind,
    pub selection: Option<VolumeSelection>,
    pub auto_eligible: bool,
    pub label: Option<String>,
    pub filesystem: Option<String>,
    pub total: Option<u64>,
    pub free: Option<u64>,
    pub available: Option<u64>,
    pub status: &'static str,
}

#[derive(Serialize)]
pub struct VolumeInventory {
    pub supported: bool,
    pub volumes: Vec<Volume>,
}

pub fn volumes() -> std::io::Result<VolumeInventory> {
    #[cfg(windows)]
    return windows::volumes();
    #[cfg(not(windows))]
    Ok(VolumeInventory {
        supported: false,
        volumes: vec![],
    })
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{
        collections::HashMap, ffi::OsString, fs, io, os::windows::ffi::OsStringExt, path::Path,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetFinalPathNameByHandleW, GetLogicalDrives,
        GetVolumeInformationW, GetVolumeNameForVolumeMountPointW, GetVolumePathNamesForVolumeNameW,
        VOLUME_NAME_GUID,
    };

    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE,
    };

    pub(super) fn final_path(file: &fs::File) -> Option<PathBuf> {
        use std::os::windows::io::AsRawHandle;
        let mut buffer = vec![0; 512];
        loop {
            let size = unsafe {
                GetFinalPathNameByHandleW(
                    file.as_raw_handle(),
                    buffer.as_mut_ptr(),
                    buffer.len() as u32,
                    VOLUME_NAME_GUID,
                )
            } as usize;
            if size == 0 || size > 32_768 {
                return None;
            }
            if size < buffer.len() {
                return Some(path(&buffer[..size]));
            }
            buffer.resize(size + 1, 0);
        }
    }

    fn path(value: &[u16]) -> PathBuf {
        OsString::from_wide(value.split(|&c| c == 0).next().unwrap_or_default()).into()
    }

    fn label(value: &[u16]) -> String {
        String::from_utf16_lossy(value.split(|&c| c == 0).next().unwrap_or_default())
    }

    fn mount_paths(guid: &[u16]) -> Vec<PathBuf> {
        let mut length = 0;
        // The API reports the required capacity including the final terminator.
        unsafe {
            GetVolumePathNamesForVolumeNameW(guid.as_ptr(), std::ptr::null_mut(), 0, &mut length)
        };
        if length == 0 || length > 131_072 {
            return vec![];
        }
        let mut buffer = vec![0; length as usize];
        if unsafe {
            GetVolumePathNamesForVolumeNameW(
                guid.as_ptr(),
                buffer.as_mut_ptr(),
                length,
                &mut length,
            )
        } == 0
        {
            return vec![];
        }
        buffer
            .split(|&c| c == 0)
            .take_while(|part| !part.is_empty())
            .map(path)
            .collect()
    }

    #[derive(PartialEq)]
    enum Partition {
        Data,
        Protected,
        Unknown,
    }

    fn partition(guid: &str) -> Partition {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::{
            Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE},
            System::{Ioctl::*, IO::DeviceIoControl},
        };
        let device = guid.trim_end_matches('\\');
        let Ok(file) = fs::OpenOptions::new()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(device)
        else {
            return Partition::Unknown;
        };
        let mut info = PARTITION_INFORMATION_EX::default();
        let mut received = 0;
        let size = std::mem::size_of_val(&info) as u32;
        let success = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                IOCTL_DISK_GET_PARTITION_INFO_EX,
                std::ptr::null(),
                0,
                (&raw mut info).cast(),
                size,
                &mut received,
                std::ptr::null_mut(),
            )
        };
        if success == 0 || received < size {
            return Partition::Unknown;
        }
        if info.IsServicePartition {
            return Partition::Protected;
        }
        match info.PartitionStyle {
            PARTITION_STYLE_GPT => {
                let gpt = unsafe { info.Anonymous.Gpt };
                let basic =
                    windows_sys::core::GUID::from_u128(0xebd0a0a2_b9e5_4433_87c0_68b6b72699c7);
                let kind = gpt.PartitionType;
                let is_basic = (kind.data1, kind.data2, kind.data3, kind.data4)
                    == (basic.data1, basic.data2, basic.data3, basic.data4);
                // NO_DRIVE_LETTER controls default assignment. These basic
                // data partitions already have an explicit mounted letter.
                let protected_flags = GPT_BASIC_DATA_ATTRIBUTE_HIDDEN
                    | GPT_BASIC_DATA_ATTRIBUTE_SERVICE
                    | GPT_BASIC_DATA_ATTRIBUTE_SHADOW_COPY;
                if is_basic && gpt.Attributes & protected_flags == 0 {
                    Partition::Data
                } else {
                    Partition::Protected
                }
            }
            PARTITION_STYLE_MBR => match u32::from(unsafe { info.Anonymous.Mbr.PartitionType }) {
                PARTITION_IFS
                | PARTITION_FAT_12
                | PARTITION_FAT_16
                | PARTITION_FAT32
                | PARTITION_FAT32_XINT13
                | PARTITION_XINT13 => Partition::Data,
                _ => Partition::Protected,
            },
            _ => Partition::Unknown,
        }
    }

    fn system_drive(root: &[u16]) -> bool {
        use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
        let mut system = [0u16; 32768];
        let len = unsafe { GetSystemWindowsDirectoryW(system.as_mut_ptr(), system.len() as u32) };
        len >= 3 && root.get(..3) == system.get(..3)
    }

    fn probe(root: &[u16], volume: &mut Volume) -> Option<String> {
        let mut guid = [0u16; 64];
        let mut name = [0u16; 261];
        let mut filesystem = [0u16; 261];
        let mut serial = 0;
        let mut total = 0;
        let mut free = 0;
        let mut available = 0;
        // All arguments are terminated strings or writable buffers with explicit lengths.
        unsafe {
            if GetVolumeNameForVolumeMountPointW(
                root.as_ptr(),
                guid.as_mut_ptr(),
                guid.len() as u32,
            ) == 0
            {
                return None;
            }
            if GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                &mut serial,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                filesystem.as_mut_ptr(),
                filesystem.len() as u32,
            ) == 0
            {
                return None;
            }
            volume.label = Some(label(&name));
            volume.filesystem = Some(label(&filesystem));
            if GetDiskFreeSpaceExW(root.as_ptr(), &mut available, &mut total, &mut free) != 0 {
                volume.total = Some(total);
                volume.free = Some(free);
                volume.available = Some(available);
            }
        }
        volume.aliases = mount_paths(&guid)
            .into_iter()
            .filter(|mount| mount != &volume.root)
            .collect();
        let guid = label(&guid);
        let id = format!("{guid}:{serial:08x}");
        let partition = partition(&guid);
        let system = system_drive(root);
        let label_is_recovery = volume.label.as_ref().is_some_and(|name| {
            let name = name.to_ascii_lowercase();
            name.contains("recovery") || name == "system reserved" || name == "winre"
        });
        if partition == Partition::Protected || (label_is_recovery && !system) {
            volume.status = "Protected service or recovery partition";
            return Some(id);
        }
        let root = &volume.root;
        if fs::symlink_metadata(root)
            .is_ok_and(|meta| meta.is_dir() && !crate::policy::linked(&meta))
            && fs::read_dir(root)
                .is_ok_and(|mut entries| entries.next().is_none_or(|entry| entry.is_ok()))
        {
            volume.status = "Accessible";
            volume.auto_eligible =
                volume.kind == DriveKind::Fixed && (system || partition == Partition::Data);
            volume.selection = Some(VolumeSelection {
                id: id.clone(),
                root: root.clone(),
            });
        }
        Some(id)
    }

    pub(super) fn volumes() -> io::Result<VolumeInventory> {
        let mask = unsafe { GetLogicalDrives() };
        if mask == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut volumes: Vec<Volume> = vec![];
        let mut identities = HashMap::<String, usize>::new();
        for letter in b'A'..=b'Z' {
            if mask & (1 << (letter - b'A')) == 0 {
                continue;
            }
            let root = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
            let kind = match unsafe { GetDriveTypeW(root.as_ptr()) } {
                DRIVE_FIXED => DriveKind::Fixed,
                DRIVE_REMOVABLE => DriveKind::Removable,
                DRIVE_REMOTE => DriveKind::Network,
                DRIVE_CDROM => DriveKind::Optical,
                DRIVE_RAMDISK => DriveKind::RamDisk,
                _ => DriveKind::Unknown,
            };
            let mut volume = Volume {
                root: path(&root),
                aliases: vec![],
                kind,
                selection: None,
                auto_eligible: false,
                label: None,
                filesystem: None,
                total: None,
                free: None,
                available: None,
                status: "Unavailable or access denied",
            };
            if matches!(kind, DriveKind::Fixed | DriveKind::Removable) {
                if let Some(id) = probe(&root, &mut volume) {
                    if let Some(&index) = identities.get(&id) {
                        let first = &mut volumes[index];
                        if first.selection.is_some() || volume.selection.is_none() {
                            if !first.aliases.contains(&volume.root) {
                                first.aliases.push(volume.root);
                            }
                            continue;
                        }
                        volume.aliases.push(first.root.clone());
                        volume.aliases.sort();
                        volume.aliases.dedup();
                        *first = volume;
                        continue;
                    }
                    identities.insert(id, volumes.len());
                }
            } else if matches!(
                kind,
                DriveKind::Network | DriveKind::Optical | DriveKind::RamDisk
            ) {
                volume.status = "Outside drive scan scope";
            }
            volumes.push(volume);
        }
        Ok(VolumeInventory {
            supported: true,
            volumes,
        })
    }

    pub(super) fn resolve(selection: &VolumeSelection, fixed_only: bool) -> io::Result<PathBuf> {
        use std::os::windows::ffi::OsStrExt;
        let root: Vec<_> = selection
            .root
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        if !matches!(root.as_slice(), [65..=90, 58, 92, 0]) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid drive root",
            ));
        }
        let kind = match unsafe { GetDriveTypeW(root.as_ptr()) } {
            DRIVE_FIXED => DriveKind::Fixed,
            DRIVE_REMOVABLE if !fixed_only => DriveKind::Removable,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "Drive is outside scan scope",
                ))
            }
        };
        let mut volume = Volume {
            root: selection.root.clone(),
            aliases: vec![],
            kind,
            selection: None,
            auto_eligible: false,
            label: None,
            filesystem: None,
            total: None,
            free: None,
            available: None,
            status: "Unavailable",
        };
        probe(&root, &mut volume);
        if volume.selection.as_ref() != Some(selection) || (fixed_only && !volume.auto_eligible) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Drive changed or is unavailable",
            ));
        }
        // Resolve the already verified root to its volume GUID, bypassing future
        // drive-letter reassignment while traversal is running.
        let guid = selection
            .id
            .rsplit_once(':')
            .expect("verified selection has serial")
            .0;
        Ok(Path::new(guid).to_owned())
    }
}

pub fn drive_root(selection: &VolumeSelection, fixed_only: bool) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    return windows::resolve(selection, fixed_only);
    #[cfg(not(windows))]
    {
        let _ = (selection, fixed_only);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Drive scanning is available on Windows",
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn native_inventory_reports_unique_current_identities_and_capacity() {
        let inventory = volumes().unwrap();
        assert!(inventory.supported);
        assert!(!inventory.volumes.is_empty());
        let mut ids = std::collections::HashSet::new();
        for volume in inventory.volumes {
            if let Some(selection) = volume.selection {
                assert!(ids.insert(selection.id.clone()));
                assert!(drive_root(&selection, false).unwrap().is_absolute());
                assert!(volume.filesystem.is_some());
                if let (Some(total), Some(free), Some(available)) =
                    (volume.total, volume.free, volume.available)
                {
                    assert!(available <= free && available <= total);
                }
                assert!(drive_root(
                    &VolumeSelection {
                        id: String::new(),
                        ..selection
                    },
                    false
                )
                .is_err());
            }
        }
        // A hosted Windows runner must expose at least one accessible local disk.
        assert!(!ids.is_empty());
    }
}

#[cfg(windows)]
pub(crate) fn guid_path(path: &std::path::Path) -> Option<PathBuf> {
    if is_guid_path(path) {
        return Some(path.to_path_buf());
    }
    let file = directory_handle(path).ok()?;
    windows::final_path(&file)
}

#[cfg(not(windows))]
pub(crate) fn guid_path(_: &std::path::Path) -> Option<PathBuf> {
    None
}

#[cfg(windows)]
pub(crate) fn is_guid_path(path: &std::path::Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Verbatim(name)
            if name.to_str().is_some_and(|name| name.starts_with("Volume{"))))
}

#[cfg(windows)]
pub(crate) fn directory_handle(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
        )
        .open(path)
}

/// Pin the named directory against rename/replacement and verify that the
/// resolved name still belongs to the intended volume and traversal path.
pub(crate) fn pin_drive_directory(
    path: &std::path::Path,
) -> std::io::Result<Option<std::fs::File>> {
    #[cfg(windows)]
    if is_guid_path(path) {
        let file = directory_handle(path)?;
        let meta = file.metadata()?;
        if !meta.is_dir()
            || crate::policy::linked(&meta)
            || !windows::final_path(&file).is_some_and(|actual| {
                crate::policy::within(&actual, path) && crate::policy::within(path, &actual)
            })
        {
            return Err(std::io::Error::other(
                "Directory changed or crossed a volume boundary",
            ));
        }
        return Ok(Some(file));
    }
    let _ = path;
    Ok(None)
}
