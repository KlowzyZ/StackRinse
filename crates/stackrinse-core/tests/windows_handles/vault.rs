//! Live identity boundary probe. It is not a production scanner policy.
use super::*;
use std::path::Component;

#[derive(Debug, PartialEq, Eq)]
enum Classification {
    OrdinaryWithinFixture,
    Vault,
    Unverified,
}

struct Registry<'a> {
    path: &'a Path,
    root: File,
    vault: File,
}

impl Registry<'_> {
    fn classify(&self, path: &Path) -> Classification {
        self.inspect(path).unwrap_or(Classification::Unverified)
    }

    fn inspect(&self, path: &Path) -> io::Result<Classification> {
        let Ok(suffix) = path.strip_prefix(self.path) else {
            return Ok(Classification::Unverified);
        };
        let root_id = identity(&self.root)?;
        let vault_id = identity(&self.vault)?;
        let observed_root = open(self.path, true, FILE_READ_ATTRIBUTES)?;
        if identity(&observed_root)? != root_id || vault_id.0 != root_id.0 {
            return Ok(Classification::Unverified);
        }
        let mut held = Vec::new();
        let mut current = self.path.to_path_buf();
        for step in suffix.components() {
            let Component::Normal(name) = step else {
                return Ok(Classification::Unverified);
            };
            current.push(name);
            let directory = open(&current, true, FILE_READ_ATTRIBUTES)?;
            let id = identity(&directory)?;
            if id == vault_id {
                return Ok(Classification::Vault);
            }
            if id.0 != root_id.0 {
                return Ok(Classification::Unverified);
            }
            held.push(directory);
        }
        Ok(Classification::OrdinaryWithinFixture)
    }
}

#[test]
fn vault_identity_survives_renaming_and_refuses_unverified_aliases() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let original = root.path().join("vault");
    fs::create_dir_all(original.join("nested/project"))?;
    let registry = Registry {
        path: root.path(),
        root: open(root.path(), true, FILE_READ_ATTRIBUTES)?,
        // The registry witnesses identity through a deliberate fixture rename.
        // Operation-time parent pins use stricter sharing.
        vault: open_with_share(
            &original,
            true,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )?,
    };
    assert_eq!(filesystem(&registry.root)?, "NTFS");
    assert_eq!(registry.classify(&original), Classification::Vault);
    assert_eq!(
        registry.classify(&original.join("nested/project")),
        Classification::Vault
    );
    let moved = root.path().join("renamed");
    fs::rename(&original, &moved)?;
    fs::create_dir(&original)?;
    assert_eq!(registry.classify(&moved), Classification::Vault);
    assert_eq!(
        registry.classify(&moved.join("nested/project")),
        Classification::Vault
    );
    assert_eq!(
        registry.classify(&original),
        Classification::OrdinaryWithinFixture
    );
    let alias = std::process::Command::new("cmd.exe")
        .current_dir(root.path())
        .args(["/d", "/c", "mklink", "/J", "alias", "renamed"])
        .output()?;
    assert!(alias.status.success(), "{alias:?}");
    assert_eq!(
        registry.classify(&root.path().join("alias/nested")),
        Classification::Unverified
    );
    assert_eq!(
        registry.classify(&original.join("../renamed")),
        Classification::Unverified
    );
    assert_eq!(
        registry.classify(root.path().parent().unwrap()),
        Classification::Unverified
    );
    eprintln!("The live NTFS registry recognized the explicit, nested and renamed fixture vault and refused its junction alias.");
    Ok(())
}
