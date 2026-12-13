//! Explicit, metadata-only developer storage observations. This module does not
//! produce project candidates or accept requests to measure arbitrary paths.
mod catalog;
mod filesystem;

use crate::{
    policy,
    scanner::normalize_options,
    vaults::{Directory, Vaults},
    Progress, ScanError, ScanOptions,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub use catalog::{developer_locations, verified_developer_locations};

/// Identity evidence for an explicitly selected local folder. Opening the
/// directory verifies its boundary without walking its contents.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileRoot {
    pub path: PathBuf,
    identity: String,
}

pub fn profile_root(path: &Path) -> io::Result<ProfileRoot> {
    let path = crate::folder_root(path).map_err(io::Error::other)?;
    let (local, _guards) = filesystem::measurement_root(&path, &Vaults::load()?)?;
    let entry = filesystem::inspect(&local)?;
    let _guard = filesystem::Directory::open(&local, entry, true)?;
    let birth = std::fs::symlink_metadata(&local)?.created().ok();
    Ok(ProfileRoot {
        path,
        identity: format!("{:?}:{:?}:{birth:?}", entry.identity, entry.boundary),
    })
}

pub const STORAGE_RULE_VERSION: u32 = 2;
pub const STORAGE_TRAVERSAL_VERSION: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageClass {
    SharedCache,
    SharedDependencies,
    Toolchain,
    Sdk,
}

impl StorageClass {
    pub fn label(self) -> &'static str {
        match self {
            Self::SharedCache => "Shared cache",
            Self::SharedDependencies => "Shared dependencies",
            Self::Toolchain => "Installed toolchain",
            Self::Sdk => "Installed SDK",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct StorageKey {
    pub id: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DeveloperLocation {
    #[serde(flatten)]
    pub key: StorageKey,
    pub tool: String,
    pub label: String,
    pub class: StorageClass,
    pub provenance: String,
    pub evidence: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Observation {
    #[serde(flatten)]
    pub location: DeveloperLocation,
    pub logical_bytes: u64,
    pub duplicate_bytes: u64,
    pub directories: u64,
    pub files: u64,
    pub skipped: u64,
    pub incomplete: u64,
    pub covered_by: Option<String>,
    /// Session observations for separating snapshots when a root is replaced.
    pub root_identity: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct StorageReport {
    pub storage_rule_version: u32,
    pub storage_traversal_version: u32,
    pub observations: Vec<Observation>,
    pub exclusions: Vec<PathBuf>,
    pub protected_locations: Vec<PathBuf>,
    pub cancelled: bool,
    pub complete: bool,
    pub unique_logical_bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Select at least one developer storage location")]
    Empty,
    #[error("A selected storage location changed or is unavailable. Refresh the catalog and review the location again.")]
    Changed,
    #[error("Could not verify the recovery vault index: {0}")]
    Registry(io::Error),
    #[error(transparent)]
    Preferences(#[from] ScanError),
}

pub fn measure_developer_storage(
    selected: &[StorageKey],
    options: &ScanOptions,
    cancel: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<StorageReport, StorageError> {
    if selected.is_empty() {
        return Err(StorageError::Empty);
    }
    let vaults = Vaults::load().map_err(StorageError::Registry)?;
    let catalog = catalog::developer_locations_with(&vaults);
    let mut locations = Vec::new();
    for key in selected {
        let location = catalog
            .iter()
            .find(|location| &location.key == key)
            .ok_or(StorageError::Changed)?;
        if !locations
            .iter()
            .any(|existing: &DeveloperLocation| existing.key == *key)
        {
            locations.push(location.clone());
        }
    }
    measure(locations, options, &vaults, cancel, progress)
}

fn measure(
    locations: Vec<DeveloperLocation>,
    options: &ScanOptions,
    vaults: &Vaults,
    cancel: &AtomicBool,
    mut emit: impl FnMut(Progress),
) -> Result<StorageReport, StorageError> {
    let started = Instant::now();
    let options = normalize_options(options, cfg!(windows))?;
    let mut locations: Vec<_> = locations
        .into_iter()
        .map(|location| {
            let path = filesystem::measurement_root(&location.key.path, vaults);
            (location, path)
        })
        .collect();
    // Give a selected ancestor precedence and make hard-link attribution stable
    // across orderings of the same selection.
    locations.sort_by(|(left, left_path), (right, right_path)| {
        left_path
            .as_ref()
            .ok()
            .map(|(path, _)| path.components().count())
            .cmp(
                &right_path
                    .as_ref()
                    .ok()
                    .map(|(path, _)| path.components().count()),
            )
            .then_with(|| left.key.id.cmp(&right.key.id))
    });

    let mut observations = Vec::new();
    let mut accounted: Vec<(PathBuf, filesystem::Entry, String)> = Vec::new();
    let mut links = HashSet::new();
    let mut progress = Progress::default();
    let mut last = None::<Instant>;
    for (location, path) in locations {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let label = location.label.clone();
        progress.active_root = location.key.path.clone();
        // The UI sees only approved roots, never private child names.
        progress.active_directory = PathBuf::new();
        let mut row = Observation {
            location,
            logical_bytes: 0,
            duplicate_bytes: 0,
            directories: 0,
            files: 0,
            skipped: 0,
            incomplete: 0,
            covered_by: None,
            root_identity: None,
        };
        let mut tick = |row: &Observation, finish: bool| {
            if finish || last.is_none_or(|time| time.elapsed() >= Duration::from_millis(160)) {
                let status = Progress {
                    candidates: progress.candidates + u64::from(finish),
                    directories: progress.directories.saturating_add(row.directories),
                    logical_bytes: progress
                        .logical_bytes
                        .saturating_add(row.logical_bytes.saturating_sub(row.duplicate_bytes)),
                    skipped: progress.skipped.saturating_add(row.skipped),
                    warnings: progress.warnings.saturating_add(row.incomplete),
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    ..progress.clone()
                };
                emit(status.clone());
                last = Some(Instant::now());
                if finish {
                    progress = status;
                }
            }
        };
        tick(&row, false);
        match path
            .and_then(|(path, guards)| filesystem::inspect(&path).map(|info| (path, guards, info)))
        {
            Ok((path, _guards, info)) if info.directory => {
                row.root_identity = Some(format!("{:?}", info.identity));
                if let Some((_, _, ancestor)) = accounted.iter().find(|(root, previous, _)| {
                    previous.identity == info.identity
                        || (previous.boundary == info.boundary && path.starts_with(root))
                }) {
                    row.covered_by = Some(ancestor.clone());
                } else {
                    walk(
                        &path,
                        info,
                        (&options, vaults),
                        &mut links,
                        cancel,
                        &mut row,
                        &mut tick,
                    );
                    if !denied(&path, &options) {
                        accounted.push((path, info, label));
                    }
                }
            }
            _ => row.incomplete += 1,
        }
        tick(&row, true);
        observations.push(row);
    }
    let cancelled = cancel.load(Ordering::Relaxed);
    Ok(StorageReport {
        storage_rule_version: STORAGE_RULE_VERSION,
        storage_traversal_version: STORAGE_TRAVERSAL_VERSION,
        complete: !cancelled && observations.iter().all(|row| row.incomplete == 0),
        cancelled,
        unique_logical_bytes: progress.logical_bytes,
        observations,
        exclusions: options.exclusions,
        protected_locations: options.protected_projects,
    })
}

fn denied(path: &Path, options: &ScanOptions) -> bool {
    policy::system_path(path)
        || policy::excluded(path, options)
        || options
            .protected_projects
            .iter()
            .any(|protected| policy::within(path, protected))
        || path.file_name().is_some_and(|name| {
            let name = name.to_string_lossy();
            name.get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(".env."))
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    ".git"
                        | ".ssh"
                        | ".aws"
                        | ".env"
                        | ".npmrc"
                        | ".yarnrc"
                        | ".yarnrc.yml"
                        | ".pypirc"
                        | ".netrc"
                        | "_netrc"
                        | "pip.ini"
                        | "pip.conf"
                        | "credentials"
                        | "credentials.toml"
                        | "auth.json"
                        | "settings.xml"
                        | "gradle.properties"
                        | "nuget.config"
                        | "export_credentials.cfg"
                )
        })
}

fn walk(
    root: &Path,
    root_info: filesystem::Entry,
    (options, vaults): (&ScanOptions, &Vaults),
    links: &mut HashSet<filesystem::Identity>,
    cancel: &AtomicBool,
    row: &mut Observation,
    progress: &mut impl FnMut(&Observation, bool),
) {
    if denied(root, options) {
        row.skipped += 1;
        return;
    }
    let Ok(root_entries) = filesystem::Directory::open(root, root_info, true) else {
        row.incomplete += 1;
        return;
    };
    let mut directories = vec![(root.to_owned(), root_entries)];
    row.directories += 1;
    while !cancel.load(Ordering::Relaxed) {
        let Some((logical_path, directory)) = directories.last_mut() else {
            break;
        };
        let Some(entry) = directory.entries.next() else {
            directories.pop();
            continue;
        };
        let Ok(entry) = entry else {
            row.incomplete += 1;
            continue;
        };
        let path = logical_path.join(entry.file_name());
        let entry_path = entry.path();
        if denied(&path, options) {
            row.skipped += 1;
            continue;
        }
        let info = match filesystem::inspect(&entry_path) {
            Ok(info) if info.boundary == root_info.boundary => info,
            Ok(_) => {
                row.skipped += 1;
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                row.skipped += 1;
                continue;
            }
            Err(_) => {
                row.incomplete += 1;
                continue;
            }
        };
        if policy::held_vault_file(&path) {
            row.incomplete += 1;
            continue;
        }
        let _guard = if info.directory {
            match vaults.directory(&entry_path) {
                Ok(Directory::Open(guard)) => guard,
                Ok(Directory::Vault) => {
                    row.skipped += 1;
                    continue;
                }
                Err(_) => {
                    row.incomplete += 1;
                    continue;
                }
            }
        } else {
            None
        };
        // Bun's root also contains registry metadata and alias trees. Only
        // regular extracted package entries reflect this catalog row.
        if row.location.key.id == "bun-packages" {
            let at_root = logical_path.as_path() == root;
            let at_scope = logical_path.parent() == Some(root) && catalog::bun_scope(logical_path);
            if (at_root || at_scope)
                && !(info.directory
                    && ((at_root && catalog::bun_scope(&path))
                        || catalog::bun_package(&entry_path)))
            {
                row.skipped += 1;
                continue;
            }
        }
        if info.directory {
            if directories.len() >= 128 {
                row.incomplete += 1;
            } else if let Ok(entries) = filesystem::Directory::open(&entry_path, info, false) {
                directories.push((path, entries));
                row.directories += 1;
            } else {
                row.incomplete += 1;
            }
        } else {
            row.files += 1;
            row.logical_bytes = row.logical_bytes.saturating_add(info.length);
            if info.link_count > 1 && !links.insert(info.identity) {
                row.duplicate_bytes = row.duplicate_bytes.saturating_add(info.length);
            }
        }
        progress(row, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn location(id: &str, root: &Path) -> DeveloperLocation {
        DeveloperLocation {
            key: StorageKey {
                id: id.into(),
                path: root.into(),
            },
            tool: "synthetic".into(),
            label: id.into(),
            class: StorageClass::SharedCache,
            provenance: "disposable fixture".into(),
            evidence: "known test tree".into(),
        }
    }

    #[test]
    fn recovery_objects_cannot_inflate_developer_storage() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap().join("known-cache");
        let vault = root.join(crate::policy::VAULT_DIRECTORY);
        fs::create_dir_all(&vault).unwrap();
        fs::write(vault.join("private"), b"private vault bytes").unwrap();
        fs::write(
            root.join(crate::policy::VAULT_LEAF),
            b"file that escaped the vault",
        )
        .unwrap();
        fs::write(root.join("ordinary"), b"cache").unwrap();
        assert!(catalog::safe_directory(&vault, &Vaults::default()).is_err());
        let report = measure(
            vec![location("fixture", &root)],
            &ScanOptions::default(),
            &Vaults::default(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert_eq!(report.unique_logical_bytes, 5);
        assert!(!report.complete);
    }

    #[cfg(windows)]
    #[test]
    fn registered_vault_is_not_probed_or_measured_as_a_bun_package() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let caches = root.join("bun-store");
        let vault = caches.join(crate::policy::VAULT_DIRECTORY);
        fs::create_dir_all(vault.join("builds")).unwrap();
        fs::write(vault.join("package.json"), b"hidden package").unwrap();
        fs::write(vault.join("builds/item"), b"private").unwrap();
        let home = root.join("appdata");
        {
            let held = crate::volumes::directory_handle(&vault).unwrap();
            crate::vaults::register_at(&home, crate::vaults::identity(&held).unwrap()).unwrap();
        }
        let alias = caches.join("hidden@1.2.3@@@1");
        fs::rename(vault, &alias).unwrap();
        let vaults = Vaults::load_at(&home).unwrap();
        assert!(catalog::safe_directory(&alias.join("builds"), &vaults).is_err());
        let normal = caches.join("normal@1.2.3@@@1");
        fs::create_dir(&normal).unwrap();
        fs::write(normal.join("package.json"), b"{}").unwrap();
        let report = measure(
            vec![location("bun-packages", &caches)],
            &ScanOptions::default(),
            &vaults,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(report.complete);
        assert_eq!(report.unique_logical_bytes, 2);
        assert_eq!(report.observations[0].skipped, 1);
    }

    #[test]
    fn bun_measures_only_verified_packages_under_normal_and_scoped_names() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        for name in ["is-number@7.0.0@@@1", "@types/node@20.0.0@@@1"] {
            let package = root.join(name);
            fs::create_dir_all(&package).unwrap();
            fs::write(package.join("package.json"), b"{}").unwrap();
            fs::write(package.join("index.js"), b"12345").unwrap();
        }
        for name in [
            "is-number",
            "wrong@1.2.3@@@x",
            "missing@1.2.3@@@1",
            "@types/ordinary",
        ] {
            let unrelated = root.join(name);
            fs::create_dir_all(&unrelated).unwrap();
            fs::write(unrelated.join("unrelated"), b"private sentinel").unwrap();
        }
        fs::write(root.join("b3.npm"), b"registry metadata").unwrap();
        let report = measure(
            vec![location("bun-packages", &root)],
            &ScanOptions::default(),
            &Vaults::default(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(report.complete);
        assert_eq!(report.unique_logical_bytes, 14);
        assert_eq!(report.observations[0].files, 4);
    }

    #[test]
    fn overlapping_roots_links_and_sensitive_files_do_not_inflate_unique_totals() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let parent = root.join("parent");
        let child = parent.join("child");
        let sibling = root.join("sibling");
        fs::create_dir_all(&child).unwrap();
        fs::create_dir(&sibling).unwrap();
        fs::write(child.join("package"), b"sample").unwrap();
        fs::hard_link(child.join("package"), sibling.join("alias")).unwrap();
        fs::write(child.join("NuGet.Config"), b"synthetic redaction sentinel").unwrap();
        let blocked = sibling.join("hidden");
        fs::create_dir(&blocked).unwrap();
        fs::write(blocked.join("not-counted"), b"synthetic").unwrap();
        let selected = vec![
            location("child", &child),
            location("parent", &parent),
            location("sibling", &sibling),
        ];
        let options = ScanOptions {
            exclusions: vec![blocked],
            ..ScanOptions::default()
        };
        let report = measure(
            selected,
            &options,
            &Vaults::default(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(report.complete);
        assert_eq!(report.unique_logical_bytes, 6);
        assert_eq!(report.observations[0].logical_bytes, 6);
        assert_eq!(report.observations[1].duplicate_bytes, 6);
        assert_eq!(report.observations[2].covered_by.as_deref(), Some("parent"));
        assert_eq!(
            report
                .observations
                .iter()
                .map(|row| row.skipped)
                .sum::<u64>(),
            2
        );
    }

    #[test]
    fn cancelling_after_the_initial_progress_does_not_measure_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        fs::write(root.join("cache"), b"sample").unwrap();
        let cancelled = AtomicBool::new(false);
        let report = measure(
            vec![location("cache", &root)],
            &ScanOptions::default(),
            &Vaults::default(),
            &cancelled,
            |_| {
                cancelled.store(true, Ordering::Relaxed);
            },
        )
        .unwrap();
        assert!(report.cancelled);
        assert!(!report.complete);
        assert_eq!(report.unique_logical_bytes, 0);
    }

    #[test]
    fn a_client_cannot_submit_an_arbitrary_path() {
        let temp = tempfile::tempdir().unwrap();
        let key = StorageKey {
            id: "npm-content".into(),
            path: temp.path().to_owned(),
        };
        let result = measure_developer_storage(
            &[key],
            &ScanOptions::default(),
            &AtomicBool::new(false),
            |_| {},
        );
        assert!(matches!(result, Err(StorageError::Changed)));
    }
}
