//! Cleanup on Linux, with the Trash redirected into a temporary folder.
#![cfg(target_os = "linux")]

use stackrinse_core::{
    cleanup::{clean, Method, Request},
    dry_run, scan, Classification, Report, ScanOptions,
};
use std::{fs, os::unix::fs::symlink, path::Path, sync::atomic::AtomicBool};

fn file(dir: &Path, name: &str, text: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn inventory(dir: &Path) -> Report {
    scan(
        &[dir.to_owned()],
        &Default::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
}

// One test, because it points XDG_DATA_HOME at a temporary Trash.
#[test]
fn cleanup_moves_to_trash_refuses_what_it_should_and_logs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    std::env::set_var("XDG_DATA_HOME", &data);
    let trash = data.join("Trash/files");
    let log = root.join("log/cleanup-log.jsonl");

    let outside = root.join("outside");
    file(&outside, "keep.txt", "keep");
    let projects = root.join("projects");
    file(&projects, "rust/Cargo.toml", "");
    file(&projects, "rust/target/.rustc_info.json", "{}");
    file(&projects, "rust/target/debug/app", "binary");
    file(&projects, "py/pyproject.toml", "");
    file(&projects, "py/.venv/pyvenv.cfg", "home = /usr");
    symlink(&outside, projects.join("py/.venv/linked")).unwrap();
    file(&projects, "web/package.json", "{}");
    file(&projects, "web/node_modules/.package-lock.json", "{}");
    file(&projects, "web/node_modules/pkg/index.js", "x");

    let report = inventory(&projects);
    let plan = dry_run(&report);
    let find = |name: &str| {
        plan.candidates()
            .iter()
            .find(|c| c.path.ends_with(name))
            .unwrap()
            .clone()
    };
    let target = find("rust/target");
    let venv = find("py/.venv");
    let modules = find("web/node_modules");
    assert_eq!(target.classification, Classification::Rebuildable);
    assert_eq!(venv.classification, Classification::ReviewRequired);
    let options = ScanOptions::default();
    let cancel = AtomicBool::new(false);
    let run = |candidates: &[_], method, include_check| {
        clean(
            &Request {
                candidates,
                method,
                include_check,
                options: &options,
                log: Some(&log),
            },
            &cancel,
            |_| {},
        )
    };

    // Safe item: moved to the Trash.
    let outcome = run(std::slice::from_ref(&target), Method::Trash, false);
    assert!(outcome[0].done(), "{:?}", outcome[0].error);
    assert!(!target.path.exists());
    assert!(trash.join("target").join("debug/app").exists());

    // Check item: refused unless Check items were included, and never permanent.
    let outcome = run(std::slice::from_ref(&venv), Method::Trash, false);
    assert!(!outcome[0].done());
    let outcome = run(std::slice::from_ref(&venv), Method::Permanent, true);
    assert!(!outcome[0].done());
    assert!(venv.path.exists());
    let outcome = run(std::slice::from_ref(&venv), Method::Trash, true);
    assert!(outcome[0].done(), "{:?}", outcome[0].error);
    assert!(!venv.path.exists());
    // The link was moved, its target left alone.
    assert_eq!(
        fs::read_to_string(outside.join("keep.txt")).unwrap(),
        "keep"
    );

    // An item replaced by a link after the scan is refused.
    let moved = root.join("moved-node-modules");
    fs::rename(&modules.path, &moved).unwrap();
    symlink(&moved, &modules.path).unwrap();
    let outcome = run(std::slice::from_ref(&modules), Method::Permanent, false);
    assert!(!outcome[0].done());
    assert!(moved.join("pkg/index.js").exists());
    fs::remove_file(&modules.path).unwrap();
    fs::rename(&moved, &modules.path).unwrap();

    // Safe item, permanent deletion.
    let outcome = run(std::slice::from_ref(&modules), Method::Permanent, false);
    assert!(outcome[0].done(), "{:?}", outcome[0].error);
    assert!(!modules.path.exists());

    // Every attempt is logged, one JSON line each.
    let lines = fs::read_to_string(&log).unwrap();
    assert_eq!(lines.lines().count(), 6);
    for line in lines.lines() {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(value["time"].as_u64().unwrap() > 0);
        assert!(value["path"].is_string());
    }
}
