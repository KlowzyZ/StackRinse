//! Candidate native operation on one fixed-name application-owned fixture file.
#[cfg(feature = "managed-qualification")]
pub(super) use super::managed_native::bytecode_module;
pub(super) use super::managed_native::{parent, rename_fixture_leaf};
use super::*;
pub(super) const NAME: &str = "cache";
pub(super) const CONTENT: &[u8] = b"StackRinse owned NTFS fixture\n";

/// Both handles come from a freshly created disposable NTFS fixture. Only its
/// fixed leaf can be renamed. No absolute name or replacement flag is accepted.
pub(super) fn rename(file: &File, parent: &File) -> io::Result<()> {
    rename_fixture_leaf(file, parent, NAME)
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
