//! Cleanup of reviewed artifacts.
//!
//! Every item is re-checked just before it is touched: the project is scanned
//! again and the item must still be found with a tier the person approved.
//! The default method moves items to the Recycle Bin or Trash and refuses when
//! that isn't possible. Permanent deletion is explicit and Safe-tier only.

#[cfg(unix)]
#[path = "cleanup/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "cleanup/windows.rs"]
mod platform;

use crate::{policy, scanner, Candidate, Classification, ScanOptions};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// Recycle Bin on Windows, Trash on macOS and Linux. Refuses when unavailable.
    Trash,
    /// Permanent deletion. Allowed for Safe-tier items only.
    Permanent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Outcome {
    pub path: PathBuf,
    pub logical_bytes: u64,
    pub method: Method,
    /// `None` when the item was moved or deleted.
    pub error: Option<String>,
    #[serde(default)]
    pub skipped: bool,
}

impl Outcome {
    pub fn done(&self) -> bool {
        self.error.is_none()
    }
}

pub struct Request<'a> {
    /// Items from the plan the person reviewed.
    pub candidates: &'a [Candidate],
    pub method: Method,
    /// Allow Check-tier items. Never allowed with permanent deletion.
    pub include_check: bool,
    pub options: &'a ScanOptions,
    /// Append one JSON line per item to this file.
    pub log: Option<&'a Path>,
}

fn allowed(classification: Classification, method: Method, include_check: bool) -> bool {
    match classification {
        Classification::Rebuildable => true,
        Classification::ReviewRequired => include_check && method == Method::Trash,
        Classification::Protected => false,
    }
}

fn refuse(candidate: &Candidate, method: Method, error: impl Into<String>) -> Outcome {
    Outcome {
        path: candidate.path.clone(),
        logical_bytes: candidate.logical_bytes,
        method,
        error: Some(error.into()),
        skipped: true,
    }
}

#[cfg(windows)]
type Id = crate::vaults::Identity;
#[cfg(unix)]
type Id = (u64, u64);

fn id(path: &Path) -> std::io::Result<Id> {
    #[cfg(windows)]
    {
        let handle = crate::volumes::directory_handle(path)?;
        let meta = handle.metadata()?;
        if !meta.is_dir() || policy::linked(&meta) {
            return Err(std::io::Error::other("Directory changed"));
        }
        crate::vaults::identity(&handle)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = path.symlink_metadata()?;
        if !meta.is_dir() {
            return Err(std::io::Error::other("Directory changed"));
        }
        Ok((meta.dev(), meta.ino()))
    }
}

/// Only lives in the native scan. Paths sent by a client cannot supply these IDs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    owner: PathBuf,
    project: Id,
    parent: Id,
    folder: Id,
    pub(crate) entries: u64,
}

impl Snapshot {
    pub(crate) fn capture(owner: &Path, path: &Path) -> Option<Self> {
        let parent = path.parent()?;
        let folder = id(path).ok()?;
        let project = id(owner).ok()?;
        let parent = id(parent).ok()?;
        (folder.0 == project.0 && folder.0 == parent.0).then(|| Self {
            owner: owner.into(),
            project,
            parent,
            folder,
            entries: 0,
        })
    }
}

fn validate(
    candidate: &Candidate,
    request: &Request<'_>,
    cancel: &AtomicBool,
) -> Result<Vec<fs::File>, String> {
    let stale = "The folder or its contents changed. Scan again.";
    let snapshot = candidate.snapshot.as_ref().ok_or(stale)?;
    let path = &candidate.path;
    #[cfg(windows)]
    let mut guards = Vec::new();
    #[cfg(unix)]
    let guards = Vec::new();
    let ancestors: Vec<_> = path.ancestors().skip(1).collect();
    for parent in ancestors.into_iter().rev() {
        #[cfg(windows)]
        let meta = {
            let handle = crate::volumes::directory_handle(parent).map_err(|_| stale)?;
            let meta = handle.metadata().map_err(|_| stale)?;
            guards.push(handle);
            meta
        };
        #[cfg(unix)]
        let meta = parent.symlink_metadata().map_err(|_| stale)?;
        if !meta.is_dir()
            || policy::linked(&meta)
            || policy::reserved_vault(parent)
            || policy::held_vault_file(parent)
            || policy::system_path(parent)
            || policy::excluded(parent, request.options)
        {
            return Err("Protected, excluded or linked ancestor.".into());
        }
    }
    #[cfg(target_os = "linux")]
    {
        // st_dev alone cannot distinguish same-filesystem bind mounts.
        let mounts = fs::read_to_string("/proc/self/mountinfo")
            .map_err(|_| "Cannot verify mount boundaries.")?;
        for entry in mounts.lines() {
            let mount = entry
                .split_ascii_whitespace()
                .nth(4)
                .ok_or("Invalid mount information.")?
                .replace("\\040", " ")
                .replace("\\011", "\t")
                .replace("\\012", "\n")
                .replace("\\134", "\\");
            let mount = Path::new(&mount);
            if mount.starts_with(path)
                || (path.starts_with(mount)
                    && mount != snapshot.owner
                    && mount.starts_with(&snapshot.owner))
            {
                return Err("Cannot clean across a mount boundary.".into());
            }
        }
    }
    let current = scanner::recheck(&snapshot.owner, path, request.options, cancel)?;
    if !current.size_complete || current.classification == Classification::Protected {
        return Err(current.reason);
    }
    if current.snapshot != candidate.snapshot
        || current.logical_bytes != candidate.logical_bytes
        || current.classification != candidate.classification
        || current.ecosystem != candidate.ecosystem
        || current.evidence != candidate.evidence
        || !candidate.size_complete
    {
        return Err(stale.into());
    }
    let parent = path.parent().ok_or(stale)?;
    if let Some(reason) = policy::repository_boundary(parent).or_else(|| {
        policy::tracked(
            parent,
            path.file_name().and_then(|n| n.to_str()).unwrap_or(""),
            cancel,
        )
    }) {
        return Err(reason.into());
    }
    if id(path).ok() != Some(snapshot.folder)
        || id(parent).ok() != Some(snapshot.parent)
        || id(&snapshot.owner).ok() != Some(snapshot.project)
    {
        return Err(stale.into());
    }
    Ok(guards)
}

fn log_line(log: &Path, outcome: &Outcome) {
    #[derive(Serialize)]
    struct Line<'a> {
        time: u64,
        #[serde(flatten)]
        outcome: &'a Outcome,
    }
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let Ok(mut text) = serde_json::to_string(&Line { time, outcome }) else {
        return;
    };
    text.push('\n');
    if let Some(dir) = log.parent() {
        let _ = fs::create_dir_all(dir);
    }
    // The log is a convenience record; cleanup never depends on it.
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = file.write_all(text.as_bytes());
    }
}

/// Clean the requested items one at a time and report each outcome.
pub fn clean(
    request: &Request<'_>,
    cancel: &AtomicBool,
    progress: impl Fn(&Outcome),
) -> Vec<Outcome> {
    let mut outcomes = Vec::with_capacity(request.candidates.len());
    let method = request.method;
    for candidate in request.candidates {
        let attempt = || {
            if cancel.load(Ordering::Relaxed) {
                return refuse(candidate, method, "Cleanup was cancelled.");
            }
            if !allowed(candidate.classification, method, request.include_check) {
                return refuse(
                    candidate,
                    method,
                    "This item is ineligible for the selected cleanup method.",
                );
            }
            let _guards = match validate(candidate, request, cancel) {
                Ok(guards) => guards,
                Err(reason) => return refuse(candidate, method, reason),
            };
            if cancel.load(Ordering::Relaxed) {
                return refuse(candidate, method, "Cleanup was cancelled.");
            }
            let result = match method {
                #[cfg(windows)]
                Method::Trash => platform::recycle(
                    &candidate.path,
                    candidate
                        .snapshot
                        .as_ref()
                        .expect("validated identity")
                        .folder,
                ),
                #[cfg(unix)]
                Method::Trash => platform::recycle(&candidate.path),
                Method::Permanent => fs::remove_dir_all(&candidate.path)
                    .map_err(|error| format!("Deletion failed and may be partial: {error}")),
            };
            Outcome {
                path: candidate.path.clone(),
                logical_bytes: candidate.logical_bytes,
                method,
                error: result.err(),
                skipped: false,
            }
        };
        let outcome = attempt();
        if let Some(log) = request.log {
            log_line(log, &outcome);
        }
        progress(&outcome);
        outcomes.push(outcome);
    }
    outcomes
}
