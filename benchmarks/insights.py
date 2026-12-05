"""Measure StackRinse's Rust insights and SQLite comparison on a synthetic inventory."""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile

SOURCE = r'''
#![allow(dead_code)]
mod settings { pub type Result<T> = std::result::Result<T, String>; }
mod history;
use stackrinse_core::{Candidate, Classification, Cost, Project, Report};
use std::{hint::black_box, path::PathBuf, time::Instant};

fn fixture(after: bool) -> Report {
    let mut report = Report::default();
    for n in 0..10000u64 {
        let path = PathBuf::from(format!("/fixture/project-{n:05}"));
        let bytes = 1024 + n + if after && n % 2 == 0 { 8192 } else { 0 };
        let project = Project {
            candidates: (0..4).map(|item| Candidate {
                path: path.join(format!("artifact-{item}")),
                ecosystem: "Node.js",
                evidence: Some(".package-lock.json".into()),
                category: "Dependencies".into(),
                logical_bytes: bytes,
                size_complete: true,
                classification: if item == 0 && n % 10 == 0 {
                    Classification::Protected
                } else {
                    Classification::ReviewRequired
                },
                reason: String::new(),
                rebuild: "Fixture guidance".into(),
                cost: Cost::High,
            }).collect(),
            path,
            name: format!("project-{n:05}"),
            ecosystems: vec!["Node.js".into()],
            logical_bytes: bytes * 4,
            last_activity: None,
            LOCKFILES
            protected: false,
            boundary_reason: None,
        };
        report.projects.push(project);
    }
    report
}

fn samples<R>(mut f: impl FnMut() -> R) -> Vec<u64> {
    black_box(f());
    (0..21).map(|_| {
        let started = Instant::now();
        black_box(f());
        started.elapsed().as_nanos() as u64
    }).collect()
}

fn main() {
    let earlier = fixture(false);
    let later = fixture(true);
    let dir = tempfile::tempdir().unwrap();
    let store = history::HistoryStore(dir.path().into());
    for (n, report) in [&earlier, &later].into_iter().enumerate() {
        store.record(history::Snapshot::capture(report, history::ScanTiming {
            completed_at_ms: 100 + n as i64, duration_ms: 1,
        }).unwrap()).unwrap();
    }
    let checked = serde_json::to_value(store.compare(1, 2).unwrap()).unwrap();
    assert_eq!(checked["growth"]["count"], 5000);
    assert_eq!(checked["logical_bytes_delta"], 163840000);
    let comparison = samples(|| store.compare(1, 2).unwrap());
    let insight: Option<Vec<u64>> = INSIGHT;
    println!("{}", serde_json::json!({
        "projects": 10000, "candidates_per_inventory": 40000,
        "sqlite_compare_ns": comparison, "derive_insights_ns": insight,
    }));
}
'''


def build(checkout, target, binary):
    script_path = checkout / "apps/stackrinse-desktop/src-tauri/src/history.rs"
    core = checkout / "crates/stackrinse-core"
    with tempfile.TemporaryDirectory(prefix="stackrinse-insights-bench-") as temporary:
        root = Path(temporary)
        (root / "src/history").mkdir(parents=True)
        shutil.copyfile(script_path, root / "src/history.rs")
        shutil.copyfile(script_path.with_suffix("") / "export.rs", root / "src/history/export.rs")
        current = (core / "src/insights.rs").is_file()
        source = SOURCE.replace(
            "LOCKFILES", "lockfiles: vec![]," if current else "",
        ).replace("INSIGHT", "Some(samples(|| stackrinse_core::insights::projects(&later)))" if current else "None")
        (root / "src/main.rs").write_text(source)
        (root / "Cargo.toml").write_text(f"""
[package]
name = "stackrinse-insight-perf"
version = "0.0.0"
edition = "2021"
[dependencies]
stackrinse-core = {{ path = {json.dumps(str(core))} }}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
sha2 = "0.10"
fs2 = "0.4"
tempfile = "3"
rusqlite = {{ version = "0.43", features = ["bundled", "limits"] }}
""")
        subprocess.run(["cargo", "build", "--release", "--target-dir", str(target)],
                       cwd=root, check=True)
    shutil.copy2(target / "release/stackrinse-insight-perf", binary)


def measure(binary):
    binary = str(binary)
    with tempfile.TemporaryFile() as output:
        pid = os.posix_spawn(binary, [binary], os.environ,
                            file_actions=[(os.POSIX_SPAWN_DUP2, output.fileno(), 1)])
        _, status, usage = os.wait4(pid, 0)
        if os.waitstatus_to_exitcode(status):
            raise RuntimeError("Insight benchmark fixture did not produce the expected comparison")
        output.seek(0)
        result = json.load(output)
    for label in ("sqlite_compare", "derive_insights"):
        durations = result[label + "_ns"]
        if durations:
            result[label + "_median_ms"] = statistics.median(durations) / 1_000_000
    result["max_rss_kib"] = usage.ru_maxrss
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", type=Path)
    parser.add_argument("current", type=Path)
    parser.add_argument("--target-dir", required=True, type=Path)
    parser.add_argument("--pairs", type=int, default=1)
    settings = parser.parse_args()
    if settings.pairs < 1:
        parser.error("--pairs must be positive")
    target = settings.target_dir.resolve()
    with tempfile.TemporaryDirectory(prefix="stackrinse-insight-binaries-") as directory:
        binaries = {key: Path(directory) / key for key in ("baseline", "current")}
        for key, binary in binaries.items():
            build(getattr(settings, key).resolve(strict=True), target, binary)
        results = {key: [] for key in binaries}
        for index in range(settings.pairs):
            order = list(binaries) if index % 2 == 0 else list(reversed(binaries))
            for key in order:
                results[key].append(measure(binaries[key]))
    output = {key: runs[0] for key, runs in results.items()} if settings.pairs == 1 else results
    print(json.dumps(output, indent=2))


if __name__ == "__main__":
    main()
