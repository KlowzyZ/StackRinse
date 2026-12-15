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

use crate::{policy, scan, Candidate, Classification, ScanOptions};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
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

#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    pub path: PathBuf,
    pub logical_bytes: u64,
    pub method: Method,
    /// `None` when the item was moved or deleted.
    pub error: Option<String>,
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
    }
}

/// The last check before an item is removed: it must still be a real
/// directory, not a link, at the same place.
fn still_a_directory(path: &Path) -> Result<(), String> {
    let meta =
        fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if policy::linked(&meta) || !meta.is_dir() {
        return Err("The folder changed into a link or file after the scan.".into());
    }
    Ok(())
}

fn remove(path: &Path, method: Method) -> Result<(), String> {
    still_a_directory(path)?;
    match method {
        Method::Trash => platform::recycle(path),
        // remove_dir_all never follows links inside the tree.
        Method::Permanent => fs::remove_dir_all(path)
            .map_err(|error| format!("Could not delete {}: {error}", path.display())),
    }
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
    let mut by_project: BTreeMap<&Path, Vec<&Candidate>> = BTreeMap::new();
    for candidate in request.candidates {
        let project = candidate.path.parent().unwrap_or(&candidate.path);
        by_project.entry(project).or_default().push(candidate);
    }
    let mut outcomes = Vec::with_capacity(request.candidates.len());
    let mut emit = |outcome: Outcome| {
        if let Some(log) = request.log {
            log_line(log, &outcome);
        }
        progress(&outcome);
        outcomes.push(outcome);
    };
    for (project, candidates) in by_project {
        let fresh = if cancel.load(Ordering::Relaxed) {
            Err("Cleanup was cancelled.".to_string())
        } else {
            scan(&[project.to_path_buf()], request.options, cancel, |_| {})
                .map_err(|error| format!("Could not re-check the project: {error}"))
                .and_then(|report| {
                    if report.cancelled {
                        Err("Cleanup was cancelled.".into())
                    } else {
                        Ok(report)
                    }
                })
        };
        for candidate in candidates {
            let method = request.method;
            let report = match &fresh {
                Ok(report) => report,
                Err(error) => {
                    emit(refuse(candidate, method, error.clone()));
                    continue;
                }
            };
            if cancel.load(Ordering::Relaxed) {
                emit(refuse(candidate, method, "Cleanup was cancelled."));
                continue;
            }
            let current = report
                .projects
                .iter()
                .flat_map(|project| &project.candidates)
                .find(|current| current.path == candidate.path);
            let Some(current) = current else {
                emit(refuse(
                    candidate,
                    method,
                    "The folder is no longer found as a build artifact.",
                ));
                continue;
            };
            if !allowed(candidate.classification, method, request.include_check)
                || !allowed(current.classification, method, request.include_check)
            {
                let why = match current.classification {
                    Classification::Protected => current.reason.clone(),
                    Classification::ReviewRequired if method == Method::Permanent => {
                        "Permanent deletion is only for Safe items.".into()
                    }
                    _ => "This item needs review before cleanup.".into(),
                };
                emit(refuse(candidate, method, why));
                continue;
            }
            let error = remove(&candidate.path, method).err();
            emit(Outcome {
                path: candidate.path.clone(),
                logical_bytes: current.logical_bytes,
                method,
                error,
            });
        }
    }
    outcomes
}
