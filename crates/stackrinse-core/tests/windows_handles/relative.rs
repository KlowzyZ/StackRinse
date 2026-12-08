//! Candidate native operation on one fixed-name application-owned fixture file.
use super::*;
use windows_sys::{
    Wdk::Storage::FileSystem::{
        FileRenameInformation, NtSetInformationFile, FILE_RENAME_INFORMATION,
    },
    Win32::{
        Foundation::{RtlNtStatusToDosError, STATUS_PENDING, WAIT_OBJECT_0},
        System::{Threading::WaitForSingleObject, IO::IO_STATUS_BLOCK},
    },
};

pub(super) const NAME: &str = "cache";
pub(super) const CONTENT: &[u8] = b"StackRinse owned NTFS fixture\n";

/// Both handles come from a freshly created disposable NTFS fixture. Only its
/// fixed leaf can be renamed. No absolute name or replacement flag is accepted.
pub(super) fn rename(file: &File, parent: &File) -> io::Result<()> {
    rename_fixture_leaf(file, parent, NAME)
}

pub(super) fn rename_fixture_leaf(file: &File, parent: &File, leaf: &str) -> io::Result<()> {
    // The only two names are compile-time fixture constants. This test helper is
    // never reached with a renderer, journal, CLI, or environment-supplied leaf.
    if !matches!(leaf, NAME | super::generated::BYTECODE) {
        return Err(io::Error::other("unexpected fixture leaf"));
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

#[test]
fn native_directory_relative_round_trip_and_collision() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let root_handle = open(root.path(), true, FILE_READ_ATTRIBUTES)?;
    assert_eq!(filesystem(&root_handle)?, "NTFS");
    let source = root.path().join("source");
    let vault = root.path().join("vault");
    fs::create_dir(&source)?;
    fs::create_dir(&vault)?;
    let from = source.join(NAME);
    let to = vault.join(NAME);
    fs::write(&from, CONTENT)?;
    let file = open(
        &from,
        false,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | DELETE | SYNCHRONIZE,
    )?;
    let from_parent = parent(&source)?;
    let to_parent = parent(&vault)?;
    let owned = identity(&file)?;
    assert!(fs::rename(&vault, root.path().join("relocated")).is_err());
    assert!(fs::rename(&source, root.path().join("other")).is_err());
    fs::write(&to, b"distinct occupied slot")?;
    let collision = rename(&file, &to_parent).unwrap_err();
    assert!(
        matches!(collision.raw_os_error(), Some(80 | 183)),
        "{collision}"
    );
    assert_eq!(fs::read(&to)?, b"distinct occupied slot");
    assert_eq!(fs::read(&from)?, CONTENT);
    fs::remove_file(&to)?;
    rename(&file, &to_parent)?;
    assert!(!from.try_exists()?);
    assert_eq!(fs::read(&to)?, CONTENT);
    assert_eq!(identity(&file)?, owned);
    fs::write(&from, b"unrelated restoration conflict")?;
    let conflict = rename(&file, &from_parent).unwrap_err();
    assert!(
        matches!(conflict.raw_os_error(), Some(80 | 183)),
        "{conflict}"
    );
    assert_eq!(fs::read(&from)?, b"unrelated restoration conflict");
    assert_eq!(fs::read(&to)?, CONTENT);
    fs::remove_file(&from)?;
    rename(&file, &from_parent)?;
    drop(file);
    assert!(!to.try_exists()?);
    assert_eq!(identity(&open(&from, false, FILE_READ_ATTRIBUTES)?)?, owned);
    assert_eq!(fs::read(from)?, CONTENT);
    eprintln!("The NT file-information call moved a single fixture leaf relative to the held directory without replacement.");
    Ok(())
}
