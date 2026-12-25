//! Deterministic explanations over observations. This module performs no I/O
//! and cannot construct a plan or change artifact classification.
use crate::{protected, storage::StorageReport, Candidate, Classification, Cost, Project, Report};
use serde::Serialize;
use std::{collections::BTreeMap, path::PathBuf};

pub const INSIGHT_VERSION: u32 = 1;
const LIMIT: usize = 6;

#[derive(Debug, Serialize)]
pub struct RankedBytes {
    pub label: String,
    pub logical_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct ProjectConsumer {
    pub path: PathBuf,
    pub name: String,
    pub logical_bytes: u64,
    pub protected_bytes: u64,
    pub incomplete_candidates: usize,
}

#[derive(Debug, Serialize)]
pub struct Investigation {
    pub project: PathBuf,
    pub path: PathBuf,
    pub ecosystem: &'static str,
    pub category: String,
    pub logical_bytes: u64,
    pub classification: Classification,
    pub cost: Cost,
    pub evidence: String,
    pub rebuild: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_hint: Option<&'static str>,
}

#[derive(Debug, Default, Serialize)]
pub struct ProjectInsights {
    pub version: u32,
    pub complete: bool,
    pub cancelled: bool,
    pub logical_bytes: u64,
    pub protected_bytes: u64,
    pub incomplete_candidates: usize,
    pub expensive_or_unknown: usize,
    pub warnings: usize,
    pub largest: Vec<ProjectConsumer>,
    pub investigate: Vec<Investigation>,
    pub ecosystems: Vec<RankedBytes>,
    pub categories: Vec<RankedBytes>,
}

/// Keep only displayed items. These lists rank observed bytes; they do not
/// predict disposability, future effort, or the value of the data.
pub fn projects(report: &Report) -> ProjectInsights {
    let mut result = ProjectInsights {
        version: INSIGHT_VERSION,
        complete: !report.cancelled && report.warnings.is_empty(),
        cancelled: report.cancelled,
        warnings: report.warnings.len(),
        ..ProjectInsights::default()
    };
    let mut ecosystems = BTreeMap::new();
    let mut categories = BTreeMap::new();
    let mut largest = Vec::new();
    let mut investigate = Vec::new();
    for project in &report.projects {
        let mut protected_bytes = 0u64;
        let mut incomplete = 0;
        for candidate in &project.candidates {
            let bytes = candidate.logical_bytes;
            add(&mut ecosystems, candidate.ecosystem, bytes);
            add(&mut categories, &candidate.category, bytes);
            result.logical_bytes = result.logical_bytes.saturating_add(bytes);
            if protected(project, candidate) {
                protected_bytes = protected_bytes.saturating_add(bytes);
            }
            incomplete += usize::from(!candidate.size_complete);
            result.expensive_or_unknown +=
                usize::from(matches!(candidate.cost, Cost::High | Cost::Unknown));
            if !report.cancelled && bytes > 0 && !protected(project, candidate) {
                if let Some(evidence) = candidate
                    .evidence
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                {
                    keep(
                        &mut investigate,
                        bytes,
                        &candidate.path,
                        (project, candidate, evidence),
                    );
                }
            }
        }
        result.incomplete_candidates += incomplete;
        result.protected_bytes = result.protected_bytes.saturating_add(protected_bytes);
        if project.logical_bytes > 0 {
            keep(
                &mut largest,
                project.logical_bytes,
                &project.path,
                (project, protected_bytes, incomplete),
            );
        }
    }
    result.complete &= result.incomplete_candidates == 0;
    if result.complete {
        result.investigate = investigate
            .into_iter()
            .map(|(bytes, _, (project, candidate, evidence))| Investigation {
                project: project.path.clone(),
                path: candidate.path.clone(),
                ecosystem: candidate.ecosystem,
                category: candidate.category.clone(),
                logical_bytes: bytes,
                classification: candidate.classification,
                cost: candidate.cost,
                evidence: evidence.into(),
                rebuild: candidate.rebuild.clone(),
                command_hint: command_hint(project, candidate, evidence),
            })
            .collect();
    }
    result.largest = largest
        .into_iter()
        .map(
            |(bytes, _, (project, protected_bytes, incomplete_candidates))| ProjectConsumer {
                path: project.path.clone(),
                name: project.name.clone(),
                logical_bytes: bytes,
                protected_bytes,
                incomplete_candidates,
            },
        )
        .collect();
    result.ecosystems = ranked(ecosystems);
    result.categories = ranked(categories);
    result
}

/// Give an example only when the artifact evidence agrees with observed
/// resolution files. A filename cannot establish that a lockfile still matches.
fn command_hint(project: &Project, candidate: &Candidate, evidence: &str) -> Option<&'static str> {
    match (candidate.ecosystem, candidate.category.as_str()) {
        ("Rust", "Build outputs") if project.lockfiles.contains(&"Cargo.lock") => {
            Some("cargo build --locked")
        }
        ("Node.js", "Dependencies") => {
            let mut node_locks = project.lockfiles.iter().copied().filter(|name| {
                matches!(
                    *name,
                    "package-lock.json"
                        | "npm-shrinkwrap.json"
                        | "pnpm-lock.yaml"
                        | "yarn.lock"
                        | "bun.lock"
                        | "bun.lockb"
                )
            });
            let observed = node_locks.next()?;
            if node_locks.next().is_some() {
                return None;
            }
            match (observed, evidence) {
                ("package-lock.json" | "npm-shrinkwrap.json", ".package-lock.json") => {
                    Some("npm ci")
                }
                ("pnpm-lock.yaml", ".modules.yaml") => Some("pnpm install --frozen-lockfile"),
                _ => None,
            }
        }
        _ => None,
    }
}

#[derive(Debug, Serialize)]
pub struct SharedInsights {
    pub version: u32,
    pub complete: bool,
    pub logical_bytes: u64,
    pub incomplete_locations: usize,
    pub tools: Vec<RankedBytes>,
    pub classes: Vec<RankedBytes>,
}

pub fn shared(report: &StorageReport) -> SharedInsights {
    let mut tools = BTreeMap::new();
    let mut classes = BTreeMap::new();
    let mut incomplete_locations = 0;
    for row in &report.observations {
        let bytes = row.logical_bytes.saturating_sub(row.duplicate_bytes);
        incomplete_locations += usize::from(row.incomplete > 0);
        add(&mut tools, &row.location.tool, bytes);
        add(&mut classes, row.location.class.label(), bytes);
    }
    SharedInsights {
        version: INSIGHT_VERSION,
        complete: report.complete && !report.cancelled,
        logical_bytes: report.unique_logical_bytes,
        incomplete_locations,
        tools: ranked(tools),
        classes: ranked(classes),
    }
}

fn add<'a>(totals: &mut BTreeMap<&'a str, u64>, key: &'a str, bytes: u64) {
    let total = totals.entry(key).or_default();
    *total = total.saturating_add(bytes);
}

fn ranked(totals: BTreeMap<&str, u64>) -> Vec<RankedBytes> {
    let mut rows = Vec::new();
    for (name, bytes) in totals {
        if bytes > 0 {
            keep(&mut rows, bytes, name, name);
        }
    }
    rows.into_iter()
        .map(|(logical_bytes, _, name)| RankedBytes {
            label: name.to_owned(),
            logical_bytes,
        })
        .collect()
}

fn keep<'a, K: Ord + ?Sized, T>(rows: &mut Vec<(u64, &'a K, T)>, bytes: u64, key: &'a K, value: T) {
    let insertion = rows.partition_point(|(other, name, _)| (*other, key) > (bytes, *name));
    if insertion < LIMIT {
        rows.insert(insertion, (bytes, key, value));
        rows.truncate(LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn candidate(name: &str, bytes: u64, classification: Classification) -> Candidate {
        Candidate {
            snapshot: None,
            path: Path::new("project").join(name),
            ecosystem: "Node.js",
            evidence: Some("generated output marker".into()),
            category: "Dependencies".into(),
            logical_bytes: bytes,
            size_complete: true,
            classification,
            reason: String::new(),
            rebuild: "Restore dependencies from the original registry.".into(),
            cost: Cost::High,
        }
    }

    #[test]
    fn observations_and_investigations_use_different_boundaries() {
        let mut report = Report {
            projects: vec![Project {
                path: "project".into(),
                name: "Project".into(),
                ecosystems: vec!["Node.js".into()],
                logical_bytes: u64::MAX,
                last_activity: Some(0),
                protected: false,
                boundary_reason: None,
                lockfiles: vec![],
                candidates: vec![
                    candidate("protected", u64::MAX, Classification::Protected),
                    candidate("z", 30, Classification::ReviewRequired),
                    candidate("a", 30, Classification::ReviewRequired),
                    candidate("larger", 50, Classification::Rebuildable),
                ],
            }],
            ..Report::default()
        };
        report.projects[0].candidates[3].evidence = None;
        let first = projects(&report);
        assert_eq!(first.logical_bytes, u64::MAX);
        assert_eq!(first.protected_bytes, u64::MAX);
        assert_eq!(first.ecosystems[0].logical_bytes, u64::MAX);
        assert_eq!(first.investigate.len(), 2);
        assert!(first.investigate[0].path.ends_with("a"));
        assert_eq!(first.expensive_or_unknown, 4);
        assert!(first.investigate[0].command_hint.is_none());
        report.projects[0].lockfiles = vec!["package-lock.json"];
        report.projects[0].candidates[2].evidence = Some(".package-lock.json".into());
        assert_eq!(
            projects(&report).investigate[0].command_hint,
            Some("npm ci")
        );
        report.projects[0].lockfiles.push("pnpm-lock.yaml");
        assert!(projects(&report).investigate[0].command_hint.is_none());
        report.projects[0].protected = true;
        assert!(projects(&report).investigate.is_empty());
        report.projects[0].protected = false;
        report.projects[0].candidates[0].size_complete = false;
        let partial = projects(&report);
        assert_eq!(partial.incomplete_candidates, 1);
        assert!(partial.investigate.is_empty() && !partial.complete);
        report.projects[0].candidates[0].size_complete = true;
        report.warnings.push("Unreadable directory".into());
        assert!(projects(&report).investigate.is_empty());
        report.warnings.clear();
        report.cancelled = true;
        assert!(projects(&report).investigate.is_empty());
    }

    #[test]
    fn largest_is_bounded_and_ties_are_stable() {
        let mut rows = Vec::new();
        for name in ["q", "f", "e", "d", "c", "b", "a"] {
            keep(&mut rows, 1, name, name);
        }
        keep(&mut rows, 10, "p", "p");
        assert_eq!(
            rows.into_iter()
                .map(|(_, _, name)| name)
                .collect::<Vec<_>>(),
            ["p", "a", "b", "c", "d", "e"]
        );
    }
}
