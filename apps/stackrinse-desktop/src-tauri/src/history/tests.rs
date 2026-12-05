use super::*;
use stackrinse_core::{scan, ScanOptions};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Barrier},
    time::Instant,
};

fn timing(completed_at_ms: i64) -> ScanTiming {
    ScanTiming {
        completed_at_ms,
        duration_ms: 420,
    }
}

fn captured(root: &Path, options: &ScanOptions, time: i64) -> Snapshot {
    let report = scan(&[root.into()], options, &AtomicBool::new(false), |_| {}).unwrap();
    Snapshot::capture(&report, timing(time)).unwrap()
}

fn project(root: &Path, name: &str, bytes: usize) -> PathBuf {
    let directory = root.join(name);
    let artifact = directory.join("target");
    fs::create_dir_all(&artifact).unwrap();
    fs::write(directory.join("Cargo.toml"), "[package]\nname = 'example'").unwrap();
    fs::write(artifact.join(".rustc_info.json"), b"{}").unwrap();
    fs::write(artifact.join("compiled"), vec![1; bytes]).unwrap();
    directory
}

fn empty_snapshot(time: i64) -> Snapshot {
    Snapshot::capture(&Report::default(), timing(time)).unwrap()
}

#[test]
fn initializes_schema_transactionally_and_preserves_future_versions() {
    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    fs::write(store.file(), b"").unwrap(); // Interrupted creation before the migration.
    let db = store.connect().unwrap();
    let pragma = |name| {
        db.pragma_query_value(None, name, |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(pragma("user_version"), SCHEMA_VERSION);
    assert_eq!(pragma("auto_vacuum"), 1);
    assert_eq!(pragma("secure_delete"), 1);
    assert_eq!(pragma("max_page_count"), (MAX_DATABASE_BYTES / 4096) as i64);
    assert_eq!(store.list().unwrap().retention, DEFAULT_RETENTION);
    db.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(db);
    let original = fs::read(store.file()).unwrap();
    assert!(store.clear().unwrap_err().contains("schema is unsupported"));
    assert_eq!(fs::read(store.file()).unwrap(), original);
}

#[test]
fn upgrades_version_one_in_place_without_rewriting_history() {
    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    store.set_retention(12).unwrap();
    store.record(empty_snapshot(42)).unwrap();
    let db = store.connect().unwrap();
    let payload = |db: &Connection| {
        db.query_row(
            "SELECT summary, inventory FROM scans WHERE id = 1",
            [],
            |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?)),
        )
        .unwrap()
    };
    let original = payload(&db);
    db.pragma_update(None, "user_version", 1).unwrap();
    drop(db);
    let migrated = store.connect().unwrap();
    assert_eq!(payload(&migrated), original);
    assert_eq!(
        migrated
            .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        SCHEMA_VERSION
    );
    assert_eq!(store.list().unwrap().retention, 12);
    assert_eq!(store.detail(1).unwrap().entry.summary.completed_at_ms, 42);
}

#[test]
fn unreadable_database_and_malformed_records_are_preserved_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    let corrupt = b"truncated or invalid database";
    fs::write(store.file(), corrupt).unwrap();
    assert!(store
        .list()
        .err()
        .unwrap()
        .contains("Scan history is unavailable"));
    assert!(store.record(empty_snapshot(1)).is_err());
    assert_eq!(fs::read(store.file()).unwrap(), corrupt);

    fs::remove_file(store.file()).unwrap();
    store.record(empty_snapshot(1)).unwrap();
    let db = store.connect().unwrap();
    db.execute("UPDATE scans SET inventory = x'7b' WHERE id = 1", [])
        .unwrap();
    assert_eq!(store.list().unwrap().entries.len(), 1);
    assert!(store.get(1).err().unwrap().contains("invalid record"));
    store.remove(1).unwrap();
    assert!(store.list().unwrap().entries.is_empty());
}

#[cfg(unix)]
#[test]
fn database_is_private_and_existing_links_are_refused() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let alias = dir.path().join("alias");
    fs::create_dir(&app).unwrap();
    symlink(&app, &alias).unwrap();
    let store = HistoryStore(alias);
    store.record(empty_snapshot(1)).unwrap();
    let path = store.file();
    assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    let original = dir.path().join("original");
    fs::rename(&path, &original).unwrap();
    symlink(&original, &path).unwrap();
    assert!(store.clear().is_err());
    assert!(fs::symlink_metadata(path).unwrap().file_type().is_symlink());
}

#[test]
fn restart_ordering_retention_and_removal_use_persistent_ids() {
    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    store.set_retention(2).unwrap();
    store.record(empty_snapshot(3000)).unwrap();
    store.record(empty_snapshot(1000)).unwrap(); // Another instance completes its write later.
    store.record(empty_snapshot(2000)).unwrap();
    drop(store);

    let store = HistoryStore(dir.path().into());
    let index = store.list().unwrap();
    assert_eq!(index.retention, 2);
    assert_eq!(
        index
            .entries
            .iter()
            .map(|entry| (entry.id, entry.summary.completed_at_ms))
            .collect::<Vec<_>>(),
        [(1, 3000), (3, 2000)]
    );
    assert_eq!(store.get(1).unwrap().summary.duration_ms, 420);
    assert!(store.compare(1, 3).is_err());
    assert_eq!(store.compare(3, 1).unwrap().logical_bytes_delta, 0);
    store.remove(1).unwrap();
    assert!(store.get(1).is_err());
    assert_eq!(store.list().unwrap().entries[0].id, 3);
    store.clear().unwrap();
    store.record(empty_snapshot(4000)).unwrap();
    assert_eq!(store.list().unwrap().entries[0].id, 4);
    assert_eq!(store.list().unwrap().retention, 2);
    assert!(store.set_retention(0).is_err());
}

#[test]
fn concurrent_creation_and_records_do_not_lose_updates() {
    let dir = tempfile::tempdir().unwrap();
    let barrier = Barrier::new(4);
    std::thread::scope(|scope| {
        let mut workers = Vec::new();
        for i in 0..4 {
            let store = HistoryStore(dir.path().into());
            let barrier = &barrier;
            workers.push(scope.spawn(move || {
                barrier.wait();
                store.record(empty_snapshot(i)).unwrap();
            }));
        }
        for worker in workers {
            worker.join().unwrap();
        }
    });
    let store = HistoryStore(dir.path().into());
    assert_eq!(store.list().unwrap().entries.len(), 4);
    let vacuum: i64 = store
        .connect()
        .unwrap()
        .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
        .unwrap();
    assert_eq!(
        vacuum, 1,
        "concurrent initialization must retain FULL auto-vacuum"
    );
}

#[test]
fn compares_real_inventory_changes_by_path_and_artifact_attribution() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let same = project(&root, "café-engine", 12);
    let gone = project(&root, "old-build", 50);
    fs::write(same.join("package.json"), "{}").unwrap(); // Same project, multiple ecosystems.
    let before = captured(&root, &ScanOptions::default(), 1);
    assert_eq!(before.inventory.ecosystems.get("Rust"), Some(&66));
    assert!(!before.inventory.ecosystems.contains_key("Node.js"));
    let node = same.join("node_modules");
    fs::create_dir(&node).unwrap();
    fs::write(node.join(".package-lock.json"), b"{}").unwrap();
    fs::write(same.join("target/compiled"), [0; 17]).unwrap();
    fs::remove_dir_all(&gone).unwrap();
    let new = project(&root, "new-build", 7);
    let after = captured(&root, &ScanOptions::default(), 2);
    let result = compare(&before, &after).unwrap();
    assert_eq!(result.logical_bytes_delta, -36);
    assert_eq!(result.growth.unwrap().projects[0].path, same);
    assert_eq!(result.discovered.unwrap().projects[0].path, new);
    assert_eq!(result.no_longer_observed.unwrap().projects[0].path, gone);
    assert!(result
        .ecosystems
        .iter()
        .any(|bucket| bucket.name == "Node.js" && bucket.before == 0 && bucket.after == 2));
    assert!(result
        .categories
        .iter()
        .any(|bucket| bucket.name == "Build outputs" && bucket.before == 66 && bucket.after == 28));
}

#[test]
fn rejects_changed_folders_exclusions_protection_and_partial_inventories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let project = project(&root, "project", 10);
    let before = captured(&root, &ScanOptions::default(), 1);
    let other = captured(&project, &ScanOptions::default(), 2);
    assert!(compare(&before, &other)
        .err()
        .unwrap()
        .contains("different folders"));
    let protected = captured(
        &root,
        &ScanOptions {
            protected_projects: vec![project.clone()],
            ..Default::default()
        },
        2,
    );
    assert!(compare(&before, &protected).is_err());
    let excluded = captured(
        &root,
        &ScanOptions {
            exclusions: vec!["ignored".into()],
            ..Default::default()
        },
        2,
    );
    assert!(compare(&before, &excluded).is_err());
    let redundant_roots = scan(
        &[project, root.clone(), root.clone()],
        &ScanOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(redundant_roots.scope.roots, std::slice::from_ref(&root));
    let mut partial = redundant_roots.clone();
    partial.projects[0].candidates[0].size_complete = false;
    let saved = Snapshot::capture(&partial, timing(2)).unwrap();
    assert!(!saved.summary.complete);
    assert_eq!(saved.summary.incomplete_candidate_count, 1);
    assert!(compare(&before, &saved)
        .err()
        .unwrap()
        .contains("complete inventories"));
    partial.projects[0].candidates[0].size_complete = true;
    partial.warnings.push("Unreadable directory".into());
    assert!(
        !Snapshot::capture(&partial, timing(2))
            .unwrap()
            .summary
            .complete
    );
    partial.cancelled = true;
    assert!(Snapshot::capture(&partial, timing(2)).is_err());
    let opts = |exclusions| ScanOptions {
        exclusions,
        ..Default::default()
    };
    let first = captured(&root, &opts(vec!["temp".into(), "cache".into()]), 1);
    let second = captured(
        &root,
        &opts(vec!["cache".into(), "temp".into(), "cache".into()]),
        2,
    );
    assert!(compare(&first, &second).is_ok());
}

#[test]
fn large_histories_enforce_both_limits_and_keep_summary_reads_small() {
    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    store.set_retention(MAX_RETENTION).unwrap();
    for time in 0..(i64::from(MAX_RETENTION) + 3) {
        store.record(empty_snapshot(time)).unwrap();
    }
    assert_eq!(store.list().unwrap().entries.len(), MAX_RETENTION as usize);

    let started = Instant::now();
    for time in 1000..1011 {
        let mut snapshot = empty_snapshot(time);
        snapshot
            .inventory
            .warnings
            .push("w".repeat(3 * 1024 * 1024));
        store.record(snapshot).unwrap();
    }
    let recording = started.elapsed();
    let started = Instant::now();
    let index = store.list().unwrap();
    let list_time = started.elapsed();
    let size = fs::metadata(store.file()).unwrap().len();
    assert_eq!(index.entries.len(), 7);
    assert!(size <= MAX_DATABASE_BYTES);
    let db = store.connect().unwrap();
    let payload: i64 = db
        .query_row(
            "SELECT sum(length(summary) + length(inventory)) FROM scans",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(payload <= MAX_PAYLOAD_BYTES as i64);
    assert!(
        size < MAX_PAYLOAD_BYTES as u64 + 1024 * 1024,
        "expected auto-vacuum to reclaim unused database pages"
    );
    println!("11 x 3 MiB writes: {recording:?}; retained {} rows, {size} database bytes; list: {list_time:?}", index.entries.len());
}

#[test]
fn oversized_project_details_keep_totals_and_explain_unavailable_changes() {
    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    let mut snapshot = empty_snapshot(1);
    snapshot.inventory.projects = Some(vec![Project {
        path: PathBuf::from("/").join("x".repeat(MAX_INVENTORY_BYTES)),
        ecosystems: vec!["Rust".into()],
        candidate_count: 1,
        logical_bytes: 1,
        manifest_modified_unix_s: None,
        lockfiles: vec![],
    }]);
    snapshot.summary.totals.logical_bytes = 1;
    store.record(snapshot).unwrap();
    store.record(empty_snapshot(2)).unwrap();
    let detail = store.detail(1).unwrap();
    assert!(!detail.project_details_available);
    assert!(detail.largest_projects.is_empty());
    assert_eq!(detail.entry.summary.totals.logical_bytes, 1);
    let comparison = store.compare(1, 2).unwrap();
    assert!(comparison.growth.is_none());
    assert_eq!(comparison.logical_bytes_delta, -1);
}

#[test]
fn exports_unicode_json_and_safe_csv_without_overwriting() {
    use export::{Format, Source};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let project_path = project(&root, "東京-café", 30);
    let mut snapshot = captured(&root, &ScanOptions::default(), 1000);
    snapshot
        .inventory
        .warnings
        .push(" \u{feff}=HYPERLINK(\"example\")\r\n,ñ".into());
    let json = root.join("inventário.json");
    let csv = root.join("inventário.csv");
    export::save(&json, Format::Json, Source::History { id: 5 }, &snapshot).unwrap();
    export::save(&csv, Format::Csv, Source::Fresh, &snapshot).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&json).unwrap()).unwrap();
    assert_eq!(value["format_version"], 1);
    assert_eq!(value["source"]["kind"], "history");
    assert_eq!(value["summary"]["totals"]["logical_bytes"], 32);
    assert_eq!(
        value["inventory"]["projects"][0]["path"],
        project_path.to_str().unwrap()
    );
    assert!(value["summary"].get("scope_key").is_none());
    let content = fs::read_to_string(&csv).unwrap();
    assert!(content.starts_with('\u{feff}'));
    assert!(content.contains("東京-café"));
    assert!(content.contains("\"' \u{feff}=HYPERLINK(\"\"example\"\")\r\n,ñ\","));
    assert!(content.contains("\"fresh_scan\""));
    assert!(export::save(&csv, Format::Csv, Source::Fresh, &snapshot)
        .unwrap_err()
        .contains("already exists"));
    assert_eq!(fs::read_to_string(&csv).unwrap(), content);
    assert!(export::save(
        &root.join("incorrect.txt"),
        Format::Csv,
        Source::Fresh,
        &snapshot
    )
    .is_err());
    let count = fs::read_dir(&root).unwrap().count();
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        snapshot
            .inventory
            .roots
            .push(PathBuf::from(std::ffi::OsString::from_vec(vec![0xff])));
        let invalid = root.join("invalid.json");
        assert!(export::save(&invalid, Format::Json, Source::Fresh, &snapshot).is_err());
        assert!(!invalid.exists());
    }
    assert_eq!(fs::read_dir(&root).unwrap().count(), count);
}

#[test]
fn pre_upgrade_snapshots_stay_readable_and_compare_only_with_their_rule_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    project(&root, "shared", 20);
    let report = scan(
        &[root],
        &ScanOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let store = HistoryStore(dir.path().join("history"));
    let legacy_scope = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(1, &report.scope)).unwrap())
    );
    for completed_at in [1, 2] {
        let legacy = Snapshot::capture(&report, timing(completed_at)).unwrap();
        let mut summary = serde_json::to_value(&legacy.summary).unwrap();
        let fields = summary.as_object_mut().unwrap();
        fields.remove("discovery_rule_version");
        fields.insert("scope_key".into(), legacy_scope.clone().into());
        let db = store.connect().unwrap();
        db.execute(
            "INSERT INTO scans (completed_at_ms, summary, inventory) VALUES (?1, ?2, ?3)",
            params![
                completed_at,
                serde_json::to_vec(&summary).unwrap(),
                serde_json::to_vec(&legacy.inventory).unwrap()
            ],
        )
        .unwrap();
    }
    let current = Snapshot::capture(&report, timing(3)).unwrap();
    assert_ne!(legacy_scope, current.summary.scope_key);
    store.record(current).unwrap();
    assert_eq!(
        store
            .list()
            .unwrap()
            .entries
            .iter()
            .map(|entry| entry.summary.discovery_rule_version)
            .collect::<Vec<_>>(),
        [DISCOVERY_RULE_VERSION, 1, 1]
    );
    assert_eq!(
        store.detail(1).unwrap().largest_projects[0].logical_bytes,
        22
    );
    assert_eq!(store.compare(1, 2).unwrap().logical_bytes_delta, 0);
    assert!(store
        .compare(2, 3)
        .err()
        .unwrap()
        .contains("different discovery rules"));
    let old_export = dir.path().canonicalize().unwrap().join("previous.json");
    export::save(
        &old_export,
        export::Format::Json,
        export::Source::History { id: 1 },
        &store.get(1).unwrap(),
    )
    .unwrap();
    let view: serde_json::Value = serde_json::from_slice(&fs::read(old_export).unwrap()).unwrap();
    assert_eq!(view["summary"]["discovery_rule_version"], 1);
}

#[test]
fn new_ecosystems_reach_history_breakdowns_comparisons_and_both_exports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let dart = root.join("café-dart");
    let php = root.join("composer");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../crates/stackrinse-core/tests/fixtures/ecosystem-markers");
    let put = |path: PathBuf, data: &[u8]| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    put(dart.join("pubspec.yaml"), b"name: cafe");
    for name in ["package_config.json", "package_graph.json"] {
        put(
            dart.join(".dart_tool").join(name),
            &fs::read(fixtures.join(name)).unwrap(),
        );
    }
    put(php.join("composer.json"), br#"{"name":"example/project"}"#);
    for (name, fixture) in [
        ("autoload.php", "composer-autoload.txt"),
        ("composer/autoload_real.php", "composer-autoload-real.txt"),
        ("composer/installed.json", "composer-installed.json"),
    ] {
        put(
            php.join("vendor").join(name),
            &fs::read(fixtures.join(fixture)).unwrap(),
        );
    }
    let store = HistoryStore(root.join("local-data"));
    let before = captured(&root, &ScanOptions::default(), 1);
    assert!(before.summary.complete);
    let dart_bytes = before.inventory.ecosystems["Dart"];
    let php_bytes = before.inventory.ecosystems["PHP"];
    assert_eq!(before.summary.totals.logical_bytes, dart_bytes + php_bytes);
    store.record(before).unwrap();

    put(dart.join(".dart_tool/local"), b"12345");
    let after = captured(&root, &ScanOptions::default(), 2);
    store.record(after).unwrap();
    let result = store.compare(1, 2).unwrap();
    assert_eq!(result.logical_bytes_delta, 5);
    assert!(result
        .ecosystems
        .iter()
        .any(|bucket| bucket.name == "Dart" && bucket.after == dart_bytes + 5));
    let report = store.get(2).unwrap();
    assert_eq!(
        report.inventory.categories["Tooling metadata"],
        dart_bytes + 5
    );
    for (name, format) in [
        ("fresh.json", export::Format::Json),
        ("saved.csv", export::Format::Csv),
    ] {
        let path = root.join(name);
        export::save(&path, format, export::Source::History { id: 2 }, &report).unwrap();
        let text = fs::read_to_string(path).unwrap();
        assert!(text.contains("discovery_rule_version"));
        assert!(text.contains("Dart") && text.contains("PHP") && text.contains("café-dart"));
    }
}

#[test]
fn developer_storage_comparisons_and_exports_keep_inventory_domains_separate() {
    use crate::history::export::{save, Format, Source};
    use stackrinse_core::storage::{
        DeveloperLocation, Observation, StorageClass, StorageKey, StorageReport,
    };

    let dir = tempfile::tempdir().unwrap();
    let store = HistoryStore(dir.path().into());
    let snapshot = |time, logical_bytes, root_identity: &str| {
        Snapshot::capture_storage(
            &StorageReport {
                storage_rule_version: 1,
                storage_traversal_version: 1,
                observations: vec![Observation {
                    location: DeveloperLocation {
                        key: StorageKey {
                            id: "npm-content".into(),
                            path: dir.path().join("content"),
                        },
                        tool: "npm".into(),
                        label: "Content cache".into(),
                        class: StorageClass::SharedCache,
                        evidence: "Synthetic fixture".into(),
                        provenance: "Test".into(),
                    },
                    logical_bytes,
                    duplicate_bytes: 2,
                    directories: 1,
                    files: 3,
                    skipped: 0,
                    incomplete: 0,
                    covered_by: None,
                    root_identity: Some(root_identity.into()),
                }],
                cancelled: false,
                complete: true,
                unique_logical_bytes: logical_bytes - 2,
                exclusions: vec![],
                protected_locations: vec![],
            },
            timing(time),
        )
        .unwrap()
    };
    store.record(empty_snapshot(1)).unwrap();
    store.record(snapshot(2, 10, "same")).unwrap();
    store.record(snapshot(3, 14, "same")).unwrap();
    store.record(snapshot(4, 16, "replaced")).unwrap();
    assert_eq!(store.compare(2, 3).unwrap().logical_bytes_delta, 4);
    assert!(store
        .compare(1, 3)
        .err()
        .unwrap()
        .contains("storage domain"));
    assert!(store
        .compare(3, 4)
        .err()
        .unwrap()
        .contains("different folders"));
    let saved = store.get(3).unwrap();
    assert_eq!(saved.summary.candidate_count, 0);
    assert_eq!(saved.summary.storage_count, 1);
    assert_eq!(saved.summary.totals.reviewable_bytes, 0);
    let json = dir.path().join("storage.json");
    save(&json, Format::Json, Source::History { id: 3 }, &saved).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&fs::read(json).unwrap()).unwrap();
    assert_eq!(json["kind"], "developer_storage_inventory");
    assert_eq!(json["summary"]["totals"]["logical_bytes"], 12);
    assert_eq!(json["inventory"]["storage"][0]["duplicate_bytes"], 2);
    let csv = dir.path().join("storage.csv");
    save(&csv, Format::Csv, Source::DeveloperStorage, &saved).unwrap();
    let csv = fs::read_to_string(csv).unwrap();
    assert!(csv.contains("\"developer_storage_scan\""));
    assert!(csv.contains("\"storage_location\""));
    assert!(csv.contains("\"Shared cache\""));
}

#[test]
fn compatible_project_changes_report_decreases_and_concentration() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let largest = project(&root, "largest", 90);
    let other = project(&root, "other", 8);
    project(&root, "small-a", 4);
    project(&root, "small-b", 2);
    fs::write(other.join("Cargo.lock"), "synthetic evidence").unwrap();
    let before = captured(&root, &ScanOptions::default(), 1);
    fs::write(largest.join("target/compiled"), [0; 5]).unwrap();
    let after = captured(&root, &ScanOptions::default(), 2);
    let comparison = compare(&before, &after).unwrap();
    let decline = comparison.decline.unwrap();
    assert_eq!(decline.count, 1);
    assert_eq!(decline.projects[0].path, largest);
    assert_eq!(decline.projects[0].before, Some(92));
    assert_eq!(decline.projects[0].after, Some(7));
    let share = comparison.largest_three_share.unwrap();
    assert_eq!(share.before_basis_points, 9642);
    assert_eq!(share.after_basis_points, 8518);
    let projects = after.inventory.projects.as_ref().unwrap();
    assert_eq!(
        projects
            .iter()
            .find(|project| project.path == other)
            .unwrap()
            .lockfiles,
        ["Cargo.lock"]
    );
}

#[test]
fn monitoring_baseline_requires_complete_compatible_history() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let project = project(&root, "sample", 100);
    let history = HistoryStore(directory.path().join("history"));
    let options = ScanOptions::default();
    assert_eq!(
        history
            .record_observation(captured(&root, &options, 1), true)
            .unwrap(),
        (1, None)
    );
    fs::write(project.join("target/compiled"), [0; 200]).unwrap();
    let changed = ScanOptions {
        exclusions: vec!["other".into()],
        ..ScanOptions::default()
    };
    assert_eq!(
        history
            .record_observation(captured(&root, &changed, 2), true)
            .unwrap(),
        (2, None)
    );
    let mut incomplete = captured(&root, &options, 3);
    incomplete.summary.complete = false;
    assert_eq!(
        history.record_observation(incomplete, true).unwrap(),
        (3, None)
    );
    assert_eq!(
        history
            .record_observation(captured(&root, &options, 4), true)
            .unwrap(),
        (4, Some(102))
    );
}

#[test]
fn monitoring_cannot_compare_a_rebound_directory_at_the_same_path() {
    use stackrinse_core::storage::profile_root;

    let directory = tempfile::tempdir().unwrap();
    let parent = directory.path().canonicalize().unwrap();
    let root = parent.join("work");
    fs::create_dir(&root).unwrap();
    project(&root, "sample", 100);
    let history = HistoryStore(parent.join("history"));
    let options = ScanOptions::default();
    let binding = [profile_root(&root).unwrap()];
    let old = captured(&root, &options, 1);
    history.record(old).unwrap();
    let old = captured(&root, &options, 2)
        .bind_profile_roots(&binding)
        .unwrap();
    assert_eq!(history.record_observation(old, true).unwrap(), (2, None));

    fs::rename(&root, parent.join("original-work")).unwrap();
    fs::create_dir(&root).unwrap();
    project(&root, "sample", 200);
    let binding = [profile_root(&root).unwrap()];
    let rebound = |time| {
        captured(&root, &options, time)
            .bind_profile_roots(&binding)
            .unwrap()
    };
    assert_eq!(
        history.record_observation(rebound(3), true).unwrap(),
        (3, None)
    );
    assert!(history.compare(2, 3).is_err());
    assert_eq!(
        history.record_observation(rebound(4), true).unwrap(),
        (4, Some(202))
    );
}

#[test]
fn reading_an_empty_history_does_not_create_a_database() {
    let directory = tempfile::tempdir().unwrap();
    let history = HistoryStore(directory.path().join("unused"));
    let index = history.list().unwrap();
    assert_eq!(index.retention, DEFAULT_RETENTION);
    assert!(index.entries.is_empty());
    assert!(!history.0.exists());

    history.set_retention(10).unwrap();
    assert_eq!(history.list().unwrap().retention, 10);
}
