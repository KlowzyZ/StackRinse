//! Native operations shared by the Windows fixture probes and the internal build.
use std::{
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::fs::OpenOptionsExt,
    os::windows::io::AsRawHandle,
    path::Path,
    ptr::null_mut,
};
use windows_sys::{
    Wdk::Storage::FileSystem::{
        FileRenameInformation, NtSetInformationFile, FILE_RENAME_INFORMATION,
    },
    Win32::Storage::FileSystem::*,
    Win32::{
        Foundation::{RtlNtStatusToDosError, STATUS_PENDING, WAIT_OBJECT_0},
        System::{Threading::WaitForSingleObject, IO::IO_STATUS_BLOCK},
    },
};

pub(super) fn native(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

// Concrete structure/class pairings are fixed at the call sites.
macro_rules! information {
    ($handle:expr,$class:expr,$ty:ty) => {{
        let mut info = <$ty>::default();
        // SAFETY: a live handle, writable aligned buffer, and exact structure size.
        native(unsafe {
            GetFileInformationByHandleEx(
                $handle.as_raw_handle(),
                $class,
                (&raw mut info).cast(),
                size_of::<$ty>() as u32,
            )
        })?;
        info
    }};
}

pub(super) fn open(path: &Path, directory: bool, access: u32) -> io::Result<File> {
    open_with_share(path, directory, access, FILE_SHARE_READ)
}

pub(super) fn open_with_share(
    path: &Path,
    directory: bool,
    access: u32,
    sharing: u32,
) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(access)
        .share_mode(sharing)
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
        )
        .open(path)?;
    let tag = information!(file, FileAttributeTagInfo, FILE_ATTRIBUTE_TAG_INFO);
    let standard = information!(file, FileStandardInfo, FILE_STANDARD_INFO);
    if tag.FileAttributes
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
        || standard.Directory != directory
        || (!directory && standard.NumberOfLinks != 1)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected kind, reparse point or link count",
        ));
    }
    Ok(file)
}

pub(super) fn identity(file: &File) -> io::Result<(u64, [u8; 16])> {
    let info = information!(file, FileIdInfo, FILE_ID_INFO);
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

pub(super) fn filesystem(file: &File) -> io::Result<String> {
    let mut name = [0u16; 64];
    // SAFETY: the filesystem name buffer is writable; optional outputs are null.
    native(unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    })?;
    Ok(String::from_utf16_lossy(
        &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())],
    ))
}

pub(super) use information;

pub(super) fn bytecode_module(leaf: &str) -> Option<&str> {
    let module = leaf.strip_suffix(".cpython-312.pyc")?;
    let (first, rest) = module.as_bytes().split_first()?;
    if module.len() > 64
        || !(first.is_ascii_alphabetic() || *first == b'_')
        || !rest
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    {
        return None;
    }
    let upper = module.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
    {
        return None;
    }
    Some(module)
}

pub(super) fn rename_fixture_leaf(file: &File, parent: &File, leaf: &str) -> io::Result<()> {
    // Caller has already pinned the registered parents and artifact. At the
    // native boundary only a single constrained ASCII leaf is accepted.
    if !matches!(leaf, "cache" | "artifact.stackrinse-held") && bytecode_module(leaf).is_none() {
        return Err(io::Error::other("unexpected managed artifact leaf"));
    }
    if identity(file)?.0 != identity(parent)?.0 {
        return Err(io::Error::other("fixture identities span volumes"));
    }
    let name: Vec<u16> = leaf.encode_utf16().collect();
    let bytes = size_of_val(name.as_slice());
    let length = offset_of!(FILE_RENAME_INFORMATION, FileName) + bytes;
    let mut buffer = vec![0usize; length.div_ceil(size_of::<usize>())];
    let record = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut completion = IO_STATUS_BLOCK::default();
    completion.Anonymous.Status = STATUS_PENDING;
    // SAFETY: native-aligned storage covers the initialized header and fixed UTF-16
    // leaf. The handles remain live and the buffers are kept until completion.
    let status = unsafe {
        (*record).RootDirectory = parent.as_raw_handle();
        (*record).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(
            name.as_ptr(),
            (&raw mut (*record).FileName).cast::<u16>(),
            name.len(),
        );
        let result = NtSetInformationFile(
            file.as_raw_handle(),
            &mut completion,
            record.cast(),
            length as u32,
            FileRenameInformation,
        );
        if result == STATUS_PENDING {
            // OpenOptions creates a synchronous handle. If a provider returns
            // pending anyway, never release buffers before the kernel is done.
            if WaitForSingleObject(file.as_raw_handle(), 10_000) != WAIT_OBJECT_0 {
                std::process::abort();
            }
            let completed = std::ptr::read_volatile(&raw const completion.Anonymous.Status);
            if completed == STATUS_PENDING {
                std::process::abort();
            }
            completed
        } else {
            result
        }
    };
    if status == 0 {
        Ok(())
    } else {
        eprintln!(
            "Native fixture rename returned NTSTATUS 0x{:08x}",
            status as u32
        );
        Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ))
    }
}

pub(super) fn parent(path: &Path) -> io::Result<File> {
    // NTFS opens the destination parent for writing during the native call.
    // Allow that access, while still refusing an incompatible delete open.
    open_with_share(
        path,
        true,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )
}
