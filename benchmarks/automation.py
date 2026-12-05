"""Measure the native scheduling model, alert bookkeeping, and history writes on Linux."""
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
mod automation { pub mod model; }
mod settings;
mod history;
use automation::model::{Alert, AlertKind, AlertPrefs, Automation, Profile, ScheduleSpec, Scope};
use history::{HistoryStore, ScanTiming, Snapshot};
use stackrinse_core::{monitoring::{Cadence, FreeSpace}, Report};
use std::{hint::black_box, time::Instant};

fn main() {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().canonicalize().unwrap();
    let scope = Scope::Folders { roots: vec![path.clone()] };
    let bindings = scope.bind(&settings::Settings::default()).unwrap();
    let mut scheduled = Automation::default();
    for number in 0..32 {
        scheduled.save(None, Profile {
            id: 0, name: format!("Fixture {number}"), scope: scope.clone(), bindings: bindings.clone(),
            remember: true, schedule: None, last_success_at_ms: None,
        }, Some(ScheduleSpec { cadence: Cadence::Daily, enabled: true, allow_drive_schedule: false }), 1000).unwrap();
    }
    let due = scheduled.profiles[0].schedule.unwrap().next_at_ms;
    let start = Instant::now();
    for _ in 0..100_000 {
        assert!(!black_box(&scheduled).has_due(black_box(due - 1)));
    }
    let pending_check_ns = start.elapsed().as_nanos() as u64 / 100_000;
    let missed = (0..101).map(|_| {
        let mut state = scheduled.clone();
        let start = Instant::now();
        let result = state.claim(None, due + 100 * Cadence::Daily.interval(), 1000).unwrap();
        let elapsed = start.elapsed().as_nanos() as u64;
        assert!(result.is_none() && state.events.len() == 32);
        elapsed
    }).collect::<Vec<_>>();

    let mut alerts = Automation::default();
    alerts.set_alert_preferences(AlertPrefs {
        free_space: Some(FreeSpace { minimum_bytes: Some(100), minimum_percent: Some(10) }),
        ..Default::default()
    }, 1000);
    let sample = |subject: String| Alert { id: 0, kind: AlertKind::FreeSpace, subject, at_ms: 1000,
        active: true, dismissed: false, value: Some(10), detail: None, history_id: None };
    for number in 0..96 {
        alerts.alert(sample(format!("volume-{number}")), true);
    }
    let observation = sample("volume-0".into());
    let start = Instant::now();
    for _ in 0..100_000 {
        alerts.alert(black_box(observation.clone()), true);
    }
    let unchanged_alert_ns = start.elapsed().as_nanos() as u64 / 100_000;
    assert_eq!(alerts.alerts.len(), 96);

    let report = Report::default();
    let snapshot = |index| Snapshot::capture(&report, ScanTiming { completed_at_ms: index, duration_ms: 1 }).unwrap()
        .bind_profile_roots(&bindings).unwrap();
    let plain = HistoryStore(path.join("plain"));
    let observed = HistoryStore(path.join("with-growth"));
    for history in [&plain, &observed] {
        for index in 0..50 {
            history.record(snapshot(index)).unwrap();
        }
    }
    let write = |history: &HistoryStore, with_growth: bool, index| {
        let saved = snapshot(index);
        let start = Instant::now();
        let (_, baseline) = history.record_observation(saved, with_growth).unwrap();
        let elapsed = start.elapsed().as_nanos() as u64;
        assert_eq!(baseline, with_growth.then_some(0));
        elapsed
    };
    let mut plain_writes = Vec::new();
    let mut observed_writes = Vec::new();
    for index in 50..81 {
        if index % 2 == 0 {
            plain_writes.push(write(&plain, false, index));
            observed_writes.push(write(&observed, true, index));
        } else {
            observed_writes.push(write(&observed, true, index));
            plain_writes.push(write(&plain, false, index));
        }
    }

    println!("{}", serde_json::json!({
        "profiles": 32, "retained_alerts": 96,
        "pending_check_ns": pending_check_ns, "advance_32_expired_ns": missed,
        "unchanged_alert_ns": unchanged_alert_ns, "plain_history_write_ns": plain_writes,
        "history_write_with_baseline_ns": observed_writes,
    }));
}
'''


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--target-dir", type=Path, required=True)
    settings = parser.parse_args()
    if not hasattr(os, "wait4") or os.uname().sysname != "Linux":
        parser.error("the RSS measurement requires Linux")
    checkout = settings.checkout.resolve(strict=True)
    target = settings.target_dir.resolve()
    native = checkout / "apps/stackrinse-desktop/src-tauri/src"
    core = checkout / "crates/stackrinse-core"
    with tempfile.TemporaryDirectory(prefix="stackrinse-automation-bench-") as temporary:
        root = Path(temporary)
        (root / "src/history").mkdir(parents=True)
        (root / "src/automation").mkdir()
        for relative in ("settings.rs", "history.rs", "history/export.rs", "automation/model.rs"):
            shutil.copyfile(native / relative, root / "src" / relative)
        (root / "src/main.rs").write_text(SOURCE)
        (root / "Cargo.toml").write_text(f"""
[package]
name = "stackrinse-automation-perf"
version = "0.0.0"
edition = "2021"
[dependencies]
stackrinse-core = {{ path = {json.dumps(str(core))} }}
serde = {{ version = "1", features = ["derive", "rc"] }}
serde_json = "1"
sha2 = "0.10"
fs2 = "0.4"
libc = "0.2"
tempfile = "3"
rusqlite = {{ version = "0.43", features = ["bundled", "limits"] }}
""")
        subprocess.run(["cargo", "build", "--release", "--target-dir", str(target)], cwd=root, check=True)
    binary = str(target / "release/stackrinse-automation-perf")
    with tempfile.TemporaryFile() as output:
        pid = os.posix_spawn(binary, [binary], os.environ,
                            file_actions=[(os.POSIX_SPAWN_DUP2, output.fileno(), 1)])
        _, status, usage = os.wait4(pid, 0)
        if os.waitstatus_to_exitcode(status):
            raise RuntimeError("Automation performance fixture failed")
        output.seek(0)
        report = json.load(output)
    for name in ("advance_32_expired", "plain_history_write", "history_write_with_baseline"):
        report[name + "_median_ms"] = statistics.median(report[name + "_ns"]) / 1_000_000
    report["peak_rss_kib"] = usage.ru_maxrss
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
