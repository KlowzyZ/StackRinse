use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, PathBuf},
};
use tempfile::NamedTempFile;

const MAX_SETTINGS_BYTES: u64 = 1024 * 1024;
pub(crate) const LOCATION_SCHEMA: u32 = 1;
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    Dark,
    Light,
    System,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Workspace {
    pub id: u64,
    pub name: String,
    pub folders: Vec<PathBuf>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecentScan {
    pub label: String,
    pub roots: Vec<PathBuf>,
    pub kind: stackrinse_core::ScopeKind,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    pub roots: Vec<PathBuf>,
    pub appearance: Appearance,
    pub excluded_names: Vec<String>,
    pub protected_projects: Vec<PathBuf>,
    pub review_policy_version: u64,
    pub excluded_paths: Vec<PathBuf>,
    pub location_schema: u32,
    pub workspaces: Vec<Workspace>,
    pub next_workspace_id: u64,
    pub recent_scans: Vec<RecentScan>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub include_prerelease_updates: bool,
    #[serde(skip_serializing_if = "crate::automation::model::Automation::is_default")]
    pub(crate) automation: std::sync::Arc<crate::automation::model::Automation>,
}

impl Settings {
    fn migrate_locations(&mut self) {
        if self.location_schema == 0 {
            self.location_schema = LOCATION_SCHEMA;
            self.next_workspace_id = 2;
            if !self.roots.is_empty() {
                self.workspaces.push(Workspace {
                    id: 1,
                    name: "Saved folders".into(),
                    folders: self.roots.clone(),
                });
            }
        }
    }

    fn validate(&self) -> Result<()> {
        if self.roots.len() > 64 || self.protected_projects.len() > 16_384 {
            return Err("Too many saved locations.".into());
        }
        if self.location_schema > LOCATION_SCHEMA
            || self.workspaces.len() > 64
            || self.recent_scans.len() > 8
            || self.excluded_paths.len() > 512
        {
            return Err("The saved locations exceed supported limits.".into());
        }
        let mut ids = std::collections::HashSet::new();
        for workspace in &self.workspaces {
            if workspace.id == 0
                || workspace.id >= self.next_workspace_id
                || !ids.insert(workspace.id)
                || workspace.name.trim().is_empty()
                || workspace.name.len() > 100
                || workspace.name.chars().any(char::is_control)
                || workspace.folders.len() > 64
            {
                return Err("Use a workspace name of 1 to 100 bytes and up to 64 folders.".into());
            }
        }
        for path in self
            .roots
            .iter()
            .chain(&self.protected_projects)
            .chain(&self.excluded_paths)
            .chain(self.workspaces.iter().flat_map(|w| &w.folders))
            .chain(self.recent_scans.iter().flat_map(|s| &s.roots))
        {
            if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
                return Err("A saved location is invalid.".into());
            }
        }
        if self.excluded_names.len() > 512
            || self.excluded_names.iter().any(|s| {
                s.is_empty()
                    || s == "."
                    || s == ".."
                    || s.len() > 255
                    || s.contains(['/', '\\', '\0'])
                    || s.chars().any(char::is_control)
            })
        {
            return Err("Use single directory names for exclusions.".into());
        }
        self.automation.validate()
    }
}

/// Only this fixed file within the OS application config directory is writable via IPC.
/// The sibling lock serializes read-modify-replace across app instances.
pub struct Store(pub PathBuf);

impl Store {
    fn file(&self) -> PathBuf {
        self.0.join("settings.json")
    }

    pub fn read(&self) -> Result<Settings> {
        let path = self.file();
        // Reject existing special entries (including FIFOs) before attempting a read.
        // The config directory is local, trusted user state, never a scan target.
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => {}
            Ok(_) => return Err("The settings path must be a regular file.".into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut settings = Settings::default();
                settings.migrate_locations();
                return Ok(settings);
            }
            Err(error) => return Err(error.to_string()),
        }
        let file = File::open(path).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        file.take(MAX_SETTINGS_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err("The settings file exceeds the size limit.".into());
        }
        let mut settings: Settings = serde_json::from_slice(&bytes)
            .map_err(|e| format!("Cannot read {}: {e}", self.file().display()))?;
        settings.migrate_locations();
        settings.validate()?;
        Ok(settings)
    }

    pub fn update(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        self.try_update(|settings| {
            change(settings);
            Ok(())
        })
    }

    pub(crate) fn inventory_lock(&self) -> Result<Option<File>> {
        self.ensure_directory()?;
        let path = self.0.join("inventory.lock");
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.file_type().is_file() => {
                return Err("The inventory lock must be a regular file.".into())
            }
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.to_string()),
        }
        let mut open = OpenOptions::new();
        open.create(true).truncate(false).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
            open.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = open.open(path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.file_type().is_file() {
            return Err("The inventory lock must be a regular file.".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return Err("The inventory lock cannot be a linked file.".into());
            }
        }
        match FileExt::try_lock_exclusive(&file) {
            Ok(()) => Ok(Some(file)),
            Err(error) if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                Ok(None)
            }
            Err(error) => Err(error.to_string()),
        }
    }

    fn ensure_directory(&self) -> Result<()> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&self.0).map_err(|e| e.to_string())
    }

    #[cfg(all(windows, feature = "managed-qualification"))]
    pub(crate) fn review_lock(&self) -> Result<File> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
        };

        self.ensure_directory()?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.0.join("settings.lock"))
            .map_err(|e| e.to_string())?;
        let info = file.metadata().map_err(|e| e.to_string())?;
        if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("The review policy lock must be a regular local file.".into());
        }
        FileExt::try_lock_shared(&file).map_err(|_| "Settings are busy. Try again.".to_string())?;
        Ok(file)
    }

    pub(crate) fn try_update(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<()>,
    ) -> Result<Settings> {
        self.ensure_directory()?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("settings.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock_exclusive()
            .map_err(|_| "Settings are busy. Try again.".to_string())?;
        let mut settings = self.read()?;
        let previous = settings.clone();
        change(&mut settings)?;
        if previous.roots != settings.roots
            || previous.excluded_names != settings.excluded_names
            || previous.excluded_paths != settings.excluded_paths
            || previous.protected_projects != settings.protected_projects
        {
            settings.review_policy_version = previous
                .review_policy_version
                .checked_add(1)
                .ok_or("Cannot increment the review policy version.")?;
        }
        settings.validate()?;
        let bytes = serde_json::to_vec_pretty(&settings).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_SETTINGS_BYTES {
            return Err("The settings file exceeds the size limit.".into());
        }
        let mut tmp = NamedTempFile::new_in(&self.0).map_err(|e| e.to_string())?;
        tmp.write_all(&bytes).map_err(|e| e.to_string())?;
        tmp.as_file().sync_all().map_err(|e| e.to_string())?;
        tmp.persist(self.file()).map_err(|e| e.to_string())?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_roots_migrate_once_and_preserve_preferences() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store(tmp.path().to_path_buf());
        let folder = tmp.path().join("Mañana");
        fs::write(
            store.file(),
            serde_json::to_vec(&serde_json::json!({
                "roots": [folder], "appearance": "light", "excludedNames": ["vendor"],
                "protectedProjects": [folder]
            }))
            .unwrap(),
        )
        .unwrap();
        let first = store.read().unwrap();
        assert_eq!(
            first.workspaces[0].folders.as_slice(),
            std::slice::from_ref(&folder)
        );
        assert_eq!(first.protected_projects, [folder]);
        assert_eq!(first.excluded_names, ["vendor"]);
        assert!(matches!(first.appearance, Appearance::Light));
        store.update(|s| s.workspaces.clear()).unwrap();
        assert!(store.read().unwrap().workspaces.is_empty());
    }

    #[test]
    fn stable_release_channel_preserves_the_legacy_settings_shape() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store(tmp.path().to_owned());
        store.update(|s| s.appearance = Appearance::Light).unwrap();
        assert!(!fs::read_to_string(store.file())
            .unwrap()
            .contains("includePrereleaseUpdates"));
        store
            .update(|s| s.include_prerelease_updates = true)
            .unwrap();
        assert!(store.read().unwrap().include_prerelease_updates);
        store
            .update(|s| s.include_prerelease_updates = false)
            .unwrap();
        assert!(!fs::read_to_string(store.file())
            .unwrap()
            .contains("includePrereleaseUpdates"));
        assert!(matches!(
            store.read().unwrap().appearance,
            Appearance::Light
        ));
    }

    #[test]
    fn reverted_protection_cannot_reuse_a_preview_across_instances() {
        let tmp = tempfile::tempdir().unwrap();
        let first = Store(tmp.path().to_owned());
        let second = Store(tmp.path().to_owned());
        let initial = first.read().unwrap().review_policy_version;
        first
            .update(|settings| settings.protected_projects.push(tmp.path().join("project")))
            .unwrap();
        second
            .update(|settings| settings.protected_projects.clear())
            .unwrap();
        let restored = first.read().unwrap();
        assert!(restored.protected_projects.is_empty());
        assert_eq!(restored.review_policy_version, initial + 2);
        assert_eq!(
            first
                .update(|settings| settings.appearance = Appearance::Light)
                .unwrap()
                .review_policy_version,
            initial + 2
        );
    }

    #[test]
    fn execution_settings_are_rejected() {
        for key in [
            "execute",
            "experimentalCleanup",
            "quarantine",
            "restore",
            "purge",
            "permanentDeletion",
        ] {
            let input = serde_json::json!({(key):true});
            assert!(serde_json::from_value::<Settings>(input).is_err(), "{key}");
        }
    }
    #[test]
    fn storing_invalid_exclusions_preserves_the_existing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store(tmp.path().to_path_buf());
        store
            .update(|s| s.excluded_names = vec!["vendor".into()])
            .unwrap();
        assert!(store
            .update(|s| s.excluded_names.push("../code".into()))
            .is_err());
        assert_eq!(store.read().unwrap().excluded_names, ["vendor"]);
    }
    #[test]
    fn refuses_relative_roots_and_does_not_silently_reset_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store(tmp.path().to_path_buf());
        fs::write(store.file(), r#"{"roots":["../other"]}"#).unwrap();
        assert!(store.read().is_err());
        assert!(store.update(|_| {}).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn settings_are_private_and_existing_links_are_refused() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let tmp = tempfile::tempdir().unwrap();
        let store = Store(tmp.path().join("app"));
        store.update(|s| s.appearance = Appearance::Light).unwrap();
        assert_eq!(
            fs::metadata(store.file()).unwrap().permissions().mode() & 0o077,
            0
        );
        let moved = tmp.path().join("original");
        fs::rename(store.file(), &moved).unwrap();
        symlink(&moved, store.file()).unwrap();
        assert!(store.update(|s| s.appearance = Appearance::Dark).is_err());
    }
    #[test]
    fn corrupted_settings_are_preserved_and_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Store(tmp.path().to_path_buf());
        fs::write(store.file(), b"{").unwrap();
        assert!(store.update(|s| s.appearance = Appearance::Light).is_err());
        assert_eq!(fs::read(store.file()).unwrap(), b"{");
    }
}
