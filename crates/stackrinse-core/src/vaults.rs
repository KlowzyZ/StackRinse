//! Folders left by the retired recovery-vault preview (see docs/archive/recovery-vault.md).
//! They are recognised by name only and never inventoried, measured or cleaned.
use std::{fs::File, io, path::Path};

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Vaults;

pub(crate) enum Directory {
    Vault,
    Open(Vec<File>),
}

impl Vaults {
    pub(crate) fn load() -> io::Result<Self> {
        Ok(Self)
    }

    pub(crate) fn confirm_current(&self) -> io::Result<()> {
        Ok(())
    }

    /// Keep the checked directory pinned while callers inspect it.
    pub(crate) fn directory(&self, path: &Path) -> io::Result<Directory> {
        if crate::policy::reserved_vault(path) {
            return Ok(Directory::Vault);
        }
        let pinned = crate::volumes::pin_drive_directory(path)?;
        Ok(Directory::Open(pinned.into_iter().collect()))
    }

    pub(crate) fn chain(&self, path: &Path) -> io::Result<Directory> {
        self.directory(path)
    }
}
