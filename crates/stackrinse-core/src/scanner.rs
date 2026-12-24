use crate::{
    policy, rules,
    vaults::{Directory, Vaults},
    Candidate, Classification, Progress, Project, Report, ScanOptions, ScanScope, ScopeKind,
    TRAVERSAL_POLICY_VERSION,
};
use rayon::prelude::*;
use std::{
    borrow::Cow,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("Select at least one directory to scan")]
    NoRoots,
    #[error("Cannot scan {path}: {reason}")]
    InvalidRoot { path: PathBuf, reason: String },
    #[error("Invalid scan preferences: {0}")]
    Preferences(String),
    #[error("Could not start filesystem workers: {0}")]
    Workers(String),
}

#[derive(Clone, Copy)]
enum Traversal<'a> {
    Cli(&'a Vaults),
    Recheck(&'a Vaults, &'a Path),
    Desktop(&'a Vaults),
}

impl Traversal<'_> {
    fn directory(self, path: &Path) -> io::Result<Directory> {
        match self {
            Self::Cli(vaults) | Self::Desktop(vaults) | Self::Recheck(vaults, _) => {
                vaults.chain(path)
            }
        }
    }
}

fn vaults() -> Result<Vaults, ScanError> {
    Vaults::load().map_err(|error| ScanError::Preferences(error.to_string()))
}

fn normalize_root(path: &Path, traversal: Traversal<'_>) -> Result<PathBuf, ScanError> {
    let err = |reason: &str| ScanError::InvalidRoot {
        path: path.into(),
        reason: reason.into(),
    };
    if path.as_os_str().is_empty() || path.components().any(|c| c == Component::ParentDir) {
        return Err(err("empty or parent-relative path"));
    }
    let absolute = std::path::absolute(path).map_err(|e| err(&e.to_string()))?;
    let ancestors: Vec<_> = absolute.ancestors().collect();
    let mut guards = Vec::new();
    for ancestor in ancestors.into_iter().rev() {
        let meta = fs::symlink_metadata(ancestor).map_err(|e| err(&e.to_string()))?;
        if !meta.is_dir() || policy::linked(&meta) {
            return Err(err(
                "root or ancestor is a link, reparse point, or non-directory",
            ));
        }
        match traversal
            .directory(ancestor)
            .map_err(|e| err(&e.to_string()))?
        {
            Directory::Open(pinned) => guards.extend(pinned),
            Directory::Vault => {
                return Err(err(
                    "the selected location is inside a StackRinse recovery vault",
                ))
            }
        }
    }
    let canonical = fs::canonicalize(path).map_err(|e| err(&e.to_string()))?;
    if policy::system_path(&canonical)
        || policy::has_git_marker(&canonical)
        || canonical.to_str().is_none()
    {
        return Err(err("protected or unrepresentable location"));
    }
    Ok(canonical)
}

/// Validate an explicit folder without following links or accepting a whole drive.
pub fn folder_root(path: &Path) -> Result<PathBuf, ScanError> {
    let vaults = vaults()?;
    let root = folder_root_for(path, Traversal::Desktop(&vaults))?;
    vaults
        .confirm_current()
        .map_err(|error| ScanError::Preferences(error.to_string()))?;
    Ok(root)
}

fn folder_root_for(path: &Path, traversal: Traversal<'_>) -> Result<PathBuf, ScanError> {
    if !path.is_absolute() || path.parent().is_none() {
        return Err(ScanError::InvalidRoot {
            path: path.into(),
            reason: "Choose a folder below the filesystem root; use Drives for an entire drive"
                .into(),
        });
    }
    let root = normalize_root(path, traversal)?;
    if root.parent().is_none() {
        return Err(ScanError::InvalidRoot {
            path: path.into(),
            reason: "Choose a folder below the filesystem root".into(),
        });
    }
    let _guard = match traversal.directory(&root) {
        Ok(Directory::Open(guard)) => guard,
        _ => {
            return Err(ScanError::InvalidRoot {
                path: root,
                reason: "The folder entered a reserved or unverified location".into(),
            })
        }
    };
    fs::read_dir(&root).map_err(|error| ScanError::InvalidRoot {
        path: path.into(),
        reason: error.to_string(),
    })?;
    Ok(root)
}

fn warning(warnings: &mut Vec<String>, message: String) {
    const LIMIT: usize = 200;
    if warnings.len() < LIMIT {
        warnings.push(message);
    } else if warnings.len() == LIMIT {
        warnings.push("Additional scan warnings suppressed.".into());
    }
}

fn stopped(cancel: &AtomicBool) -> bool {
    cancel.load(Ordering::Relaxed)
}

struct MarkerMatch {
    rule: &'static rules::Rule,
    evidence: Cow<'static, str>,
}

enum Detection {
    Bytecode,
    Markers(MarkerMatch, Option<MarkerMatch>),
    /// A `node_modules` beside a manifest with no package-manager marker.
    Unmarked(&'static rules::Rule),
}

fn measure(
    owner: &Path,
    path: &Path,
    detection: Detection,
    options: &ScanOptions,
    cancel: &AtomicBool,
    protection: Option<&str>,
    traversal: Traversal<'_>,
) -> (Candidate, Option<String>) {
    let mut snapshot = crate::cleanup::Snapshot::capture(owner, path);
    let project = path.parent().expect("candidate has an owning directory");
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .expect("only Unicode candidates are measured");
    let unmarked = matches!(detection, Detection::Unmarked(_));
    let (rule, marker, conflict) = match detection {
        Detection::Bytecode => (&rules::PYTHON_BYTECODE, None, None),
        Detection::Markers(first, conflict) => (first.rule, Some(first.evidence), conflict),
        Detection::Unmarked(rule) => (rule, None, None),
    };
    let mut blocked = protection.map(str::to_owned).or_else(|| {
        conflict.as_ref().map(|second| {
            format!("{} and {} evidence overlaps in this directory. Its contents require separate inspection.", rule.ecosystem, second.rule.ecosystem)
        })
    });
    if snapshot.is_none() {
        blocked =
            Some("Cannot verify the project and artifact identities on the same volume.".into());
    }
    let mut bytes = 0u64;
    let mut read_error = None;
    let mut size_complete = true;
    let mut files = 0u64;
    let bytecode = matches!(rule.evidence, rules::Evidence::PythonBytecode);
    let mut all_bytecode = true;
    let mut mixed = false;
    let mut outside_link: Option<std::path::PathBuf> = None;
    let base_meta = fs::symlink_metadata(project);
    // Open children only after checking their metadata. In particular an
    // iterator must never open a reparse-point directory before we see it.
    let mut dirs: Vec<(usize, fs::ReadDir, Vec<fs::File>)> = Vec::new();
    let mut next = Some((path.to_path_buf(), 0usize));
    while !stopped(cancel) {
        let (entry_path, depth) = match next.take() {
            Some(entry) => entry,
            None => {
                let Some((depth, entries, _guard)) = dirs.last_mut() else {
                    break;
                };
                match std::iter::Iterator::next(entries) {
                    Some(Ok(entry)) => (entry.path(), *depth),
                    Some(Err(error)) => {
                        read_error.get_or_insert_with(|| format!("{}: {error}", path.display()));
                        size_complete = false;
                        blocked = Some("Some artifact entries could not be read.".into());
                        continue;
                    }
                    None => {
                        dirs.pop();
                        continue;
                    }
                }
            }
        };
        // The editor stores signing credentials separately from export presets.
        // Treat the artifact as protected and avoid even measuring that file.
        if rule.ecosystem == "Godot"
            && entry_path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("export_credentials.cfg"))
        {
            size_complete = false;
            blocked = Some("Godot export credentials are outside the measured cache.".into());
            continue;
        }
        if policy::held_vault_file(&entry_path) {
            size_complete = false;
            blocked = Some("Contains a reserved recovery object.".into());
            continue;
        }
        if policy::has_git_marker(&entry_path)
            || policy::excluded(&entry_path, options)
            || options
                .protected_projects
                .iter()
                .any(|p| policy::within(&entry_path, p))
            || entry_path.to_str().is_none()
        {
            size_complete = false;
            blocked = Some("Contains repository metadata, a protected path, an exclusion, or an unrepresentable name.".into());
            continue;
        }
        let meta = match fs::symlink_metadata(&entry_path) {
            Ok(m) => m,
            Err(e) => {
                size_complete = false;
                read_error.get_or_insert_with(|| format!("{}: {e}", entry_path.display()));
                blocked = Some("Some artifact metadata could not be read.".into());
                continue;
            }
        };
        if let Some(state) = &mut snapshot {
            use std::hash::{DefaultHasher, Hash, Hasher};
            // Directory enumeration order can change between scans.
            let mut hash = DefaultHasher::new();
            entry_path
                .strip_prefix(path)
                .unwrap_or(&entry_path)
                .hash(&mut hash);
            meta.file_type().hash(&mut hash);
            meta.len().hash(&mut hash);
            meta.modified().ok().hash(&mut hash);
            meta.created().ok().hash(&mut hash);
            state.entries = state.entries.wrapping_add(hash.finish());
        }
        match policy::link_kind(&meta) {
            policy::LinkKind::None => {}
            // A link inside the artifact is measured as the link itself and never
            // followed. Cleanup removes the link and leaves its target alone.
            policy::LinkKind::Link if depth > 0 => {
                match fs::read_link(&entry_path) {
                    Ok(target) => {
                        #[cfg(windows)]
                        if crate::volumes::is_guid_path(&target)
                            || target.to_string_lossy().starts_with(r"\??\Volume{")
                        {
                            blocked = Some("Contains a volume mount point.".into());
                            size_complete = false;
                            continue;
                        }
                        let parent = entry_path.parent().unwrap_or(project);
                        let resolved = policy::lexical(&parent.join(target));
                        if !policy::within(&resolved, project) {
                            outside_link.get_or_insert(entry_path);
                        }
                    }
                    // An unreadable Windows reparse point is not a known link type.
                    Err(_) if cfg!(windows) => {
                        size_complete = false;
                        blocked = Some("Contains an unrecognised reparse point.".into());
                    }
                    Err(_) => {
                        outside_link.get_or_insert(entry_path);
                    }
                }
                continue;
            }
            _ => {
                size_complete = false;
                blocked = Some("The artifact is a link, or contains a cloud placeholder or unrecognised reparse point.".into());
                continue;
            }
        }
        if base_meta
            .as_ref()
            .map_or(true, |m| policy::other_volume(m, &meta))
            || !(meta.is_dir() || meta.is_file())
        {
            size_complete = false;
            blocked = Some("Contains a mount boundary or special file.".into());
            continue;
        }
        let leaf = entry_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if depth > 0
            && (matches!(
                leaf,
                ".env" | "id_rsa" | "id_ed25519" | ".hg" | ".svn" | "export_credentials.cfg"
            ) || leaf.ends_with(".pfx")
                || leaf.ends_with(".keystore")
                || leaf.ends_with(".jks")
                || (depth == 1
                    && matches!(
                        leaf,
                        "Cargo.toml"
                            | "pyproject.toml"
                            | "pom.xml"
                            | "project.godot"
                            | "package.json"
                            | "Assets"
                            | "src"
                    )))
        {
            blocked =
                Some("Contains source, credentials or project metadata. Keep this folder.".into());
        }
        if depth == 1
            && ((rule.ecosystem == "Rust"
                && !matches!(
                    leaf,
                    "debug" | ".rustc_info.json" | "CACHEDIR.TAG" | ".cargo-lock" | ".fingerprint"
                ))
                || (name.eq_ignore_ascii_case("node_modules")
                    && meta.is_file()
                    && !leaf.starts_with('.'))
                || (name.eq_ignore_ascii_case(".pytest_cache")
                    && !matches!(leaf, "CACHEDIR.TAG" | "README.md" | ".gitignore" | "v"))
                || (rule.safe
                    && meta.is_file()
                    && matches!(
                        entry_path.extension().and_then(|e| e.to_str()),
                        Some(
                            "py" | "rs"
                                | "java"
                                | "cs"
                                | "mdx"
                                | "sqlite"
                                | "db"
                                | "zip"
                                | "pdf"
                                | "docx"
                                | "xlsx"
                                | "sql"
                                | "pem"
                                | "key"
                        )
                    )))
        {
            mixed = true;
        }
        if meta.is_file() {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
            if bytecode && (depth != 1 || !rules::bytecode_source(&entry_path, project)) {
                all_bytecode = false;
            }
        } else {
            let guard = match traversal.directory(&entry_path) {
                Ok(Directory::Open(guard)) => guard,
                Ok(Directory::Vault) | Err(_) => {
                    size_complete = false;
                    blocked.get_or_insert_with(|| {
                        "Contains a managed vault or an unverified directory.".into()
                    });
                    continue;
                }
            };
            if bytecode && depth > 0 {
                all_bytecode = false;
            }
            let entries = if depth >= 128 {
                Err(io::Error::other(
                    "Artifact directory depth exceeds the inspection limit",
                ))
            } else {
                fs::read_dir(&entry_path).map(|entries| (entries, guard))
            };
            match entries {
                Ok((entries, guard)) => dirs.push((depth + 1, entries, guard)),
                Err(error) => {
                    size_complete = false;
                    read_error.get_or_insert_with(|| format!("{}: {error}", entry_path.display()));
                    blocked = Some("Some artifact entries could not be read.".into());
                }
            }
        }
    }
    if blocked.is_none() && !stopped(cancel) {
        blocked = policy::tracked(project, name, cancel).map(str::to_owned);
    }
    if stopped(cancel) {
        size_complete = false;
        blocked.get_or_insert_with(|| "Measurement interrupted.".into());
    }
    if bytecode && (!all_bytecode || files == 0) {
        blocked.get_or_insert_with(|| "Bytecode could not be matched to adjacent source modules, or unexpected contents were found.".into());
    }
    let (classification, reason) = match blocked {
        Some(reason) => (Classification::Protected, reason),
        None if bytecode => (
            Classification::Rebuildable,
            "Only interpreter-named bytecode with corresponding source modules was observed."
                .into(),
        ),
        None if unmarked => (
            Classification::ReviewRequired,
            format!(
                "{} project without a package-manager marker in {name}. Check it was installed by a package manager.",
                rule.ecosystem
            ),
        ),
        None => match fs::symlink_metadata(path).and_then(|meta| {
            let Ok(volume) = &base_meta else { return Ok(None); };
            if policy::linked(&meta) || !meta.is_dir() || policy::other_volume(volume, &meta) {
                return Ok(None);
            }
            rules::matched_marker(path, rule, options, volume, |dir| traversal.directory(dir))
        }) {
            Ok(Some(current)) if marker.as_ref() == Some(&current) && rule.safe => (
                Classification::Rebuildable,
                format!(
                    "{} project and {current} marker found. The tool regenerates this directory.",
                    rule.ecosystem
                ),
            ),
            Ok(Some(current)) if marker.as_ref() == Some(&current) => (
                Classification::ReviewRequired,
                format!(
                    "{} project and {current} marker found. Review the directory for local changes.",
                    rule.ecosystem
                ),
            ),
            Err(error) => {
                let message = format!("Cannot verify artifact evidence: {error}");
                read_error = Some(message.clone());
                (Classification::Protected, message)
            }
            Ok(_) => {
                read_error = Some(format!(
                    "{}: artifact evidence changed during the scan.",
                    path.display()
                ));
                (
                    Classification::Protected,
                    "Artifact evidence changed during the scan.".into(),
                )
            }
        },
    };
    let (classification, reason) = match (classification, outside_link) {
        (Classification::Rebuildable, Some(link)) => (
            Classification::ReviewRequired,
            format!(
                "Contains a link to a location outside the project ({}). Cleanup removes only the link, never its target.",
                link.display()
            ),
        ),
        (Classification::Rebuildable, _) if mixed => (
            Classification::ReviewRequired,
            "May include custom files, packaged builds or release outputs. Check before recycling.".into(),
        ),
        (classification, _) => (classification, reason),
    };
    // Literal sibling entries are supporting context only. Never change eligibility.
    let mut reason = reason;
    let ignore = project.join(".gitignore");
    if !policy::excluded(&ignore, options)
        && ignore
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && !policy::linked(&m) && m.len() <= 65536)
        && rules::ignore_mentions(&ignore, name)
    {
        reason.push_str(" Also listed in the local .gitignore.");
    }
    let evidence = marker.map(|marker| match &conflict {
        Some(second) => format!(
            "{}: {marker}. {}: {}.",
            rule.ecosystem, second.rule.ecosystem, second.evidence
        ),
        None => marker.into_owned(),
    });
    let (ecosystem, category, rebuild, cost) = if let Some(second) = conflict {
        let category = if rule.category == second.rule.category {
            rule.category
        } else {
            "Mixed artifacts"
        };
        ("Mixed evidence", category, "Identify which files belong to each tool and preserve local work before regenerating anything.", crate::Cost::Unknown)
    } else {
        (rule.ecosystem, rule.category, rule.rebuild, rule.cost)
    };
    (
        Candidate {
            snapshot,
            path: path.into(),
            ecosystem,
            evidence,
            category: category.into(),
            logical_bytes: bytes,
            size_complete,
            classification,
            reason,
            rebuild: rebuild.into(),
            cost,
        },
        read_error,
    )
}

pub(crate) fn normalize_options(
    options: &ScanOptions,
    drive_scan: bool,
) -> Result<ScanOptions, ScanError> {
    fn path(p: &Path, basename: bool, drive_scan: bool) -> Result<PathBuf, ScanError> {
        if p.is_absolute() && !p.components().any(|c| c == Component::ParentDir) {
            // Match canonical scan paths (including verbatim Windows prefixes).
            if drive_scan {
                if let Some(guid) = crate::volumes::guid_path(p) {
                    return Ok(guid);
                }
                if p.symlink_metadata()
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
                {
                    return Ok(p.to_owned());
                }
                return Err(ScanError::Preferences(format!(
                    "Could not resolve protected or excluded location {}",
                    p.display()
                )));
            }
            return Ok(p.canonicalize().unwrap_or_else(|_| p.to_owned()));
        }
        if basename
            && p.components().count() == 1
            && matches!(p.components().next(), Some(Component::Normal(_)))
        {
            return Ok(p.to_owned());
        }
        Err(ScanError::Preferences(format!(
            "Invalid path rule {}",
            p.display()
        )))
    }
    Ok(ScanOptions {
        exclusions: options
            .exclusions
            .iter()
            .map(|p| path(p, true, drive_scan))
            .collect::<Result<_, _>>()?,
        protected_projects: options
            .protected_projects
            .iter()
            .map(|p| path(p, false, drive_scan))
            .collect::<Result<_, _>>()?,
    })
}

pub fn scan(
    roots: &[PathBuf],
    options: &ScanOptions,
    cancel: &AtomicBool,
    progress: impl Fn(Progress) + Sync,
) -> Result<Report, ScanError> {
    let vaults = vaults()?;
    let report = scan_impl(
        roots,
        options,
        ScopeKind::Folders,
        Traversal::Cli(&vaults),
        cancel,
        progress,
        crate::volumes::drive_root,
    )?;
    vaults
        .confirm_current()
        .map_err(|error| ScanError::Preferences(error.to_string()))?;
    Ok(report)
}

/// Scan validated workbench inputs. The CLI keeps its existing root contract.
pub fn scan_scoped(
    roots: &[PathBuf],
    options: &ScanOptions,
    kind: ScopeKind,
    cancel: &AtomicBool,
    progress: impl Fn(Progress) + Sync,
) -> Result<Report, ScanError> {
    let vaults = vaults()?;
    let report = scan_impl(
        roots,
        options,
        kind,
        Traversal::Desktop(&vaults),
        cancel,
        progress,
        crate::volumes::drive_root,
    )?;
    vaults
        .confirm_current()
        .map_err(|error| ScanError::Preferences(error.to_string()))?;
    Ok(report)
}

pub(crate) fn recheck(
    owner: &Path,
    target: &Path,
    options: &ScanOptions,
    cancel: &AtomicBool,
) -> Result<Candidate, String> {
    let vaults = Vaults::load().map_err(|e| e.to_string())?;
    let report = scan_impl(
        &[owner.to_owned()],
        options,
        ScopeKind::Folders,
        Traversal::Recheck(&vaults, target),
        cancel,
        |_| {},
        crate::volumes::drive_root,
    )
    .map_err(|e| e.to_string())?;
    vaults.confirm_current().map_err(|e| e.to_string())?;
    if report.cancelled {
        return Err("Cleanup was cancelled.".into());
    }
    if !report.warnings.is_empty() {
        return Err(report.warnings.join(" "));
    }
    report
        .projects
        .into_iter()
        .filter(|p| p.path == owner)
        .flat_map(|p| p.candidates)
        .find(|c| c.path == target)
        .ok_or_else(|| "Artifact or owning project changed. Scan again.".into())
}

fn scan_impl(
    roots: &[PathBuf],
    options: &ScanOptions,
    kind: ScopeKind,
    traversal: Traversal<'_>,
    cancel: &AtomicBool,
    progress: impl Fn(Progress) + Sync,
    resolve_drive: impl Fn(&crate::volumes::VolumeSelection, bool) -> io::Result<PathBuf>,
) -> Result<Report, ScanError> {
    let started = Instant::now();
    let drives = kind.volumes();
    let fixed_only = matches!(kind, ScopeKind::AllDrives { .. });
    #[cfg(windows)]
    let guid =
        matches!(traversal, Traversal::Recheck(_, target) if crate::volumes::is_guid_path(target));
    #[cfg(not(windows))]
    let guid = false;
    let mut options = normalize_options(options, drives.is_some() || guid)?;
    let mut targets = if let Some(drives) = drives {
        let mut ids = std::collections::HashSet::new();
        let mut targets = Vec::new();
        for drive in drives {
            let root =
                resolve_drive(drive, fixed_only).map_err(|error| ScanError::InvalidRoot {
                    path: drive.root.clone(),
                    reason: error.to_string(),
                })?;
            if ids.insert(&drive.id) {
                targets.push((root, drive.root.clone()));
            }
        }
        targets
    } else {
        roots
            .iter()
            .map(|root| {
                let path = if matches!(traversal, Traversal::Desktop(_)) {
                    folder_root_for(root, traversal)?
                } else {
                    normalize_root(root, traversal)?
                };
                let path = if guid {
                    crate::volumes::guid_path(&path)
                        .filter(|p| p == root)
                        .ok_or_else(|| ScanError::Preferences("Drive mapping changed.".into()))?
                } else {
                    path
                };
                Ok((path, root.clone()))
            })
            .collect::<Result<Vec<_>, ScanError>>()?
    };
    if targets.is_empty() {
        return Err(ScanError::NoRoots);
    }
    options.exclusions.sort();
    options.exclusions.dedup();
    options.protected_projects.sort();
    options.protected_projects.dedup();
    targets.sort_by_key(|(root, _)| root.components().count());
    let mut unique: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (root, display) in targets {
        if !unique.iter().any(|(other, _)| policy::within(&root, other)) {
            unique.push((root, display));
        }
    }
    unique.sort_unstable_by(|(root, _), (other, _)| root.cmp(other));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)))
        .build()
        .map_err(|e| ScanError::Workers(e.to_string()))?;
    #[cfg(windows)]
    let root_volume_ids = unique
        .iter()
        .map(|(root, _)| {
            crate::volumes::guid_path(root).and_then(|path| {
                path.components()
                    .next()
                    .map(|p| p.as_os_str().to_string_lossy().to_ascii_lowercase())
            })
        })
        .collect();
    #[cfg(not(windows))]
    let root_volume_ids = Vec::new();
    let mut report = Report {
        scope: ScanScope {
            roots: unique.iter().map(|(root, _)| root.clone()).collect(),
            kind,
            root_volume_ids,
            traversal_policy_version: TRAVERSAL_POLICY_VERSION,
            exclusions: options.exclusions.clone(),
            protected_projects: options.protected_projects.clone(),
        },
        ..Report::default()
    };
    let mut last = None::<Instant>;
    let drive_scan = report.scope.kind.volumes().is_some();
    let mut status = Progress::default();
    for (root, display) in unique {
        status.active_root = display;
        let root_path = root.clone();
        if stopped(cancel) {
            break;
        }
        let volume = match fs::symlink_metadata(&root) {
            Ok(meta) if meta.is_dir() && !policy::linked(&meta) => meta,
            Ok(_) => {
                warning(
                    &mut report.warnings,
                    format!("{}: scan root changed", root.display()),
                );
                continue;
            }
            Err(error) => {
                warning(&mut report.warnings, format!("{}: {error}", root.display()));
                continue;
            }
        };
        let mut owners: Vec<usize> = Vec::new();
        let mut pending = vec![root];
        while !stopped(cancel) {
            let Some(path) = pending.pop() else {
                break;
            };
            let path = path.as_path();
            if policy::has_git_marker(path)
                || (path != root_path && rules::never_descend(path))
                || policy::system_path(path)
                || policy::excluded(path, &options)
                || (drive_scan && policy::drive_discovery_skip(path, &root_path))
            {
                report.skipped += 1;
                continue;
            }
            if path.to_str().is_none() {
                warning(
                    &mut report.warnings,
                    format!(
                        "{}: skipped directory with a non-Unicode path",
                        path.display()
                    ),
                );
                continue;
            }
            match fs::symlink_metadata(path) {
                Ok(meta)
                    if meta.is_dir()
                        && !policy::linked(&meta)
                        && !policy::other_volume(&volume, &meta) => {}
                Ok(_) => {
                    report.skipped += 1;
                    continue;
                }
                Err(e) => {
                    warning(&mut report.warnings, format!("{}: {e}", path.display()));
                    continue;
                }
            }
            let _guard = match traversal.directory(path) {
                Ok(Directory::Open(guard)) => guard,
                Ok(Directory::Vault) => {
                    report.skipped += 1;
                    continue;
                }
                Err(error) => {
                    warning(&mut report.warnings, format!("{}: {error}", path.display()));
                    continue;
                }
            };
            report.directories += 1;
            if last.is_none_or(|time| time.elapsed() >= Duration::from_millis(120)) {
                status.active_directory = if drive_scan {
                    status
                        .active_root
                        .join(path.strip_prefix(&root_path).unwrap_or(path))
                } else {
                    path.to_owned()
                };
                status.directories = report.directories;
                status.projects = report.projects.len() as u64;
                status.skipped = report.skipped;
                status.warnings = report.warnings.len() as u64;
                status.elapsed_ms = started.elapsed().as_millis() as u64;
                progress(status.clone());
                last = Some(Instant::now());
                if stopped(cancel) {
                    break;
                }
            }
            while owners
                .last()
                .is_some_and(|&i| !path.starts_with(&report.projects[i].path))
            {
                owners.pop();
            }
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|name| rules::PYTHON_BYTECODE.matches_directory(name))
            {
                if let Some(owner) = owners.last().map(|&i| &mut report.projects[i]) {
                    let parent = path.parent().expect("a named directory has a parent");
                    let crosses_repository = parent.ancestors().take_while(|p| *p != owner.path)
                        .any(|p| !matches!(p.join(".git").symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound));
                    if !crosses_repository && owner.ecosystems.iter().any(|e| e == "Python") {
                        let protection = owner
                            .protected
                            .then_some("The owning project is protected.");
                        let (candidate, read_error) = measure(
                            &owner.path,
                            path,
                            Detection::Bytecode,
                            &options,
                            cancel,
                            protection,
                            traversal,
                        );
                        if !stopped(cancel) {
                            if let Some(message) = read_error {
                                warning(&mut report.warnings, message);
                            }
                            status.candidates += 1;
                            status.logical_bytes =
                                status.logical_bytes.saturating_add(candidate.logical_bytes);
                            owner.logical_bytes =
                                owner.logical_bytes.saturating_add(candidate.logical_bytes);
                            owner.candidates.push(candidate);
                        }
                        continue;
                    }
                }
            }
            let mut entries = match fs::read_dir(path) {
                Ok(entries) => entries,
                Err(e) => {
                    warning(&mut report.warnings, format!("{}: {e}", path.display()));
                    continue;
                }
            };
            let first_child = pending.len();
            let mut evidence = rules::ProjectEvidence::default();
            while !stopped(cancel) {
                let Some(entry) = entries.next() else {
                    break;
                };
                let result = entry.and_then(|entry| {
                    let kind = entry.file_type()?;
                    if kind.is_dir() {
                        if !matches!(traversal, Traversal::Recheck(_, target) if !target.starts_with(entry.path())) {
                            pending.push(entry.path());
                        }
                    } else if kind.is_symlink() {
                        report.skipped += 1;
                    } else {
                        evidence.record(&entry, &options)?;
                    }
                    Ok(())
                });
                if let Err(e) = result {
                    warning(&mut report.warnings, format!("{}: {e}", path.display()));
                }
            }
            if stopped(cancel) {
                break;
            }
            pending[first_child..].reverse();
            if pending[first_child..]
                .iter()
                .any(|p| p.ends_with("ProjectSettings"))
            {
                evidence.unity(path, &options, &volume, |dir| traversal.directory(dir));
            }
            let (ecosystems, last_activity, lockfiles) = evidence.finish();
            if ecosystems.is_empty() {
                continue;
            }
            let boundary = policy::repository_boundary(path);
            let preference = options
                .protected_projects
                .iter()
                .any(|p| policy::within(path, p));
            let protection = boundary
                .or(preference.then_some("This project is protected by a user preference."));
            let applicable: Vec<_> = rules::RULES
                .iter()
                .filter(|rule| ecosystems.iter().any(|e| e == rule.ecosystem))
                .collect();
            let mut jobs = Vec::new();
            // Select from the observed children, so a candidate is removed from
            // discovery by its actual spelling and is measured only once.
            pending
                .extract_if(first_child.., |artifact| {
                    if stopped(cancel) {
                        return false;
                    }
                    let Some(name) = artifact.file_name().and_then(|n| n.to_str()) else {
                        return false;
                    };
                    let mut matching = applicable
                        .iter()
                        .copied()
                        .filter(|rule| rule.matches_directory(name))
                        .peekable();
                    if matching.peek().is_none() || policy::excluded(artifact, &options) {
                        return false;
                    }
                    match fs::symlink_metadata(&*artifact) {
                        Ok(meta)
                            if meta.is_dir()
                                && !policy::linked(&meta)
                                && !policy::other_volume(&volume, &meta) => {}
                        Ok(_) => return false,
                        Err(error) => {
                            warning(
                                &mut report.warnings,
                                format!("{}: {error}", artifact.display()),
                            );
                            return false;
                        }
                    }
                    let _guard = match traversal.directory(artifact) {
                        Ok(Directory::Open(guard)) => guard,
                        _ => return false,
                    };
                    let mut matches = matching.filter_map(|rule| {
                        if matches!(rule.evidence, rules::Evidence::PythonBytecode) {
                            return Some(MarkerMatch {
                                rule,
                                evidence: Cow::Borrowed(""),
                            });
                        }
                        match rules::matched_marker(artifact, rule, &options, &volume, |dir| {
                            traversal.directory(dir)
                        }) {
                            Ok(marker) => marker.map(|evidence| MarkerMatch { rule, evidence }),
                            Err(error) => {
                                warning(&mut report.warnings, error.to_string());
                                None
                            }
                        }
                    });
                    let Some(first) = matches.next() else {
                        // An artifact-shaped folder of this project's tool is never
                        // searched for projects. A node_modules without a marker
                        // is still offered, in the Check tier.
                        if let Some(rule) = applicable
                            .iter()
                            .copied()
                            .find(|rule| rule.unmarked_allowed() && rule.matches_directory(name))
                        {
                            jobs.push((artifact.clone(), Detection::Unmarked(rule)));
                            return true;
                        }
                        // A source project configured in place is still searched.
                        return !rules::holds_manifest(artifact);
                    };
                    let detection =
                        if matches!(first.rule.evidence, rules::Evidence::PythonBytecode) {
                            Detection::Bytecode
                        } else {
                            let conflict =
                                matches.find(|other| other.rule.ecosystem != first.rule.ecosystem);
                            Detection::Markers(first, conflict)
                        };
                    jobs.push((artifact.clone(), detection));
                    true
                })
                .for_each(drop);
            if stopped(cancel) {
                break;
            }
            let measurements: Vec<_> = pool.install(|| {
                jobs.into_par_iter()
                    .map(|(artifact, detection)| {
                        measure(
                            path, &artifact, detection, &options, cancel, protection, traversal,
                        )
                    })
                    .collect()
            });
            if stopped(cancel) {
                break;
            }
            let candidates: Vec<_> = measurements
                .into_iter()
                .map(|(candidate, read_error)| {
                    if let Some(message) = read_error {
                        warning(&mut report.warnings, message);
                    }
                    candidate
                })
                .collect();
            let logical_bytes = candidates
                .iter()
                .fold(0u64, |sum, c| sum.saturating_add(c.logical_bytes));
            status.candidates += candidates.len() as u64;
            status.logical_bytes = status.logical_bytes.saturating_add(logical_bytes);
            owners.push(report.projects.len());
            report.projects.push(Project {
                path: path.into(),
                name: path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned(),
                ecosystems,
                logical_bytes,
                last_activity,
                lockfiles,
                protected: protection.is_some(),
                boundary_reason: boundary.map(str::to_owned),
                candidates,
            });
        }
        if stopped(cancel) {
            break;
        }
    }
    for project in &mut report.projects {
        project.candidates.sort_by(|a, b| a.path.cmp(&b.path));
    }
    report.projects.sort_by(|a, b| a.path.cmp(&b.path));
    status.directories = report.directories;
    status.projects = report.projects.len() as u64;
    status.skipped = report.skipped;
    status.warnings = report.warnings.len() as u64;
    status.elapsed_ms = started.elapsed().as_millis() as u64;
    progress(status);
    report.cancelled = stopped(cancel);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn fixture_project(root: &Path, contents: &[u8]) {
        fs::create_dir_all(root.join("node_modules")).unwrap();
        fs::write(root.join("package.json"), "{}").unwrap();
        fs::write(root.join("node_modules/.package-lock.json"), contents).unwrap();
    }

    #[test]
    fn recovery_vaults_and_held_files_stay_out_of_project_review() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let vault = root.join(".stackrinse-quarantine");
        let hidden = vault.join("private");
        fixture_project(&hidden, b"do not inventory");
        let ec = AtomicBool::new(false);
        assert!(scan(
            std::slice::from_ref(&hidden),
            &ScanOptions::default(),
            &ec,
            |_| {}
        )
        .is_err());
        let report = scan(
            std::slice::from_ref(&root),
            &ScanOptions::default(),
            &ec,
            |_| {},
        )
        .unwrap();
        assert!(report.inventory_complete());
        assert!(report.projects.is_empty());

        let project = root.join("unrelated-project");
        fixture_project(&project, b"{}");
        fs::write(
            project.join("node_modules").join(policy::VAULT_LEAF),
            b"private held bytes",
        )
        .unwrap();
        let report = scan(&[project], &ScanOptions::default(), &ec, |_| {}).unwrap();
        let item = &report.projects[0].candidates[0];
        assert_eq!(item.logical_bytes, 2);
        assert_eq!(item.classification, Classification::Protected);
        assert!(!report.inventory_complete());
    }

    #[test]
    fn drive_scope_policy_and_progress_stay_inside_disposable_fixture() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().canonicalize().unwrap();
        for area in [
            "Windows",
            "Program Files",
            "Recovery",
            "$Recycle.Bin",
            "System Volume Information",
            "Users/test/AppData",
        ] {
            fixture_project(&target.join(area).join("hidden"), b"never read");
        }
        let project_parent = if cfg!(windows) {
            let mut nested = target.clone();
            while nested.as_os_str().len() < 300 {
                nested.push("long-directory-for-drive-scan");
            }
            nested
        } else {
            target.clone()
        };
        fixture_project(&project_parent.join("Mañana"), b"{}");
        let selection = crate::volumes::VolumeSelection {
            id: "synthetic-fixed".into(),
            root: target.clone(),
        };
        let scope = ScopeKind::AllDrives {
            volumes: vec![selection.clone(), selection],
        };
        let cancel = AtomicBool::new(false);
        let last = Mutex::new(Progress::default());
        #[cfg(windows)]
        let volume_path =
            crate::volumes::guid_path(&target).expect("local fixture has a native volume identity");
        #[cfg(not(windows))]
        let volume_path = target.clone();
        let report = scan_impl(
            &[],
            &ScanOptions::default(),
            scope.clone(),
            Traversal::Desktop(&Vaults::default()),
            &cancel,
            |status| *last.lock().unwrap() = status,
            |_, fixed_only| {
                assert!(fixed_only);
                Ok(volume_path.clone())
            },
        )
        .unwrap();
        assert_eq!(report.scope.roots.len(), 1);
        assert_eq!(report.projects.len(), 1, "{:?}", report.warnings);
        assert_eq!(report.projects[0].name, "Mañana");
        assert!(report.skipped >= 6);
        assert!(report.inventory_complete());
        let last = last.into_inner().unwrap();
        assert_eq!(last.active_root, target);
        assert_eq!(last.projects, 1);
        assert_eq!(last.candidates, 1);
        assert_eq!(last.logical_bytes, 2);
        assert_eq!(last.skipped, report.skipped);
        assert_eq!(last.warnings, 0);
        assert_eq!(
            fs::read(project_parent.join("Mañana/node_modules/.package-lock.json")).unwrap(),
            b"{}"
        );

        let review = crate::dry_run(&report);
        let results = crate::cleanup::clean(
            &crate::cleanup::Request {
                candidates: review.candidates(),
                method: crate::cleanup::Method::Permanent,
                include_check: false,
                options: &ScanOptions::default(),
                log: None,
            },
            &cancel,
            |_| {},
        );
        assert!(results[0].done(), "{results:?}");
        assert!(!project_parent.join("Mañana/node_modules").exists());

        let cancelled = scan_impl(
            &[],
            &ScanOptions::default(),
            scope,
            Traversal::Desktop(&Vaults::default()),
            &cancel,
            |_| cancel.store(true, Ordering::Relaxed),
            |_, _| Ok(volume_path.clone()),
        )
        .unwrap();
        assert!(cancelled.cancelled);
        assert!(crate::dry_run(&cancelled).candidates().is_empty());
    }

    #[test]
    fn desktop_requires_explicit_drive_mode_and_reports_missing_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let volume = root.ancestors().last().unwrap();
        assert!(folder_root(volume).is_err());
        assert!(folder_root(&root.join("missing")).is_err());
    }
}
