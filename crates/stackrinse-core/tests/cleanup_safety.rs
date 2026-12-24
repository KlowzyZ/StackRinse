use stackrinse_core::{
    cleanup::{clean, Method, Request},
    scan, Candidate, ScanOptions,
};
use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn artifacts(root: &Path) -> Vec<Candidate> {
    scan(
        &[root.canonicalize().unwrap()],
        &ScanOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
    .projects
    .into_iter()
    .flat_map(|p| p.candidates)
    .collect()
}

fn project(root: &Path) {
    fs::create_dir_all(root.join("target/debug")).unwrap();
    fs::write(root.join("Cargo.toml"), "").unwrap();
    fs::write(root.join("target/.rustc_info.json"), "{}").unwrap();
    fs::write(root.join("target/debug/test"), "1234").unwrap();
}

#[test]
fn stale_replacement_content_protection_and_git_are_refused() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    project(root);
    let cancel = AtomicBool::new(false);
    let attempt = |items: &[Candidate], options: &ScanOptions| {
        assert_eq!(items.len(), 1);
        let results = clean(
            &Request {
                candidates: items,
                method: Method::Permanent,
                include_check: false,
                options,
                log: None,
            },
            &cancel,
            |_| {},
        );
        assert!(results[0].skipped);
        assert!(root.join("target/debug/test").exists());
    };
    let original = artifacts(root);
    fs::rename(root.join("target"), root.join("old")).unwrap();
    project(root);
    attempt(&original, &Default::default());
    let current = artifacts(root);
    attempt(
        &current,
        &ScanOptions {
            protected_projects: vec![root.into()],
            ..Default::default()
        },
    );
    attempt(
        &current,
        &ScanOptions {
            exclusions: vec!["debug".into()],
            ..Default::default()
        },
    );
    fs::write(root.join("target/debug/extra"), "x").unwrap();
    attempt(&current, &Default::default());
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .status()
            .unwrap()
            .success())
    };
    git(&["init", "-q"]);
    let before_git = artifacts(root);
    git(&["add", "-f", "target/debug/test"]);
    attempt(&before_git, &Default::default());
}

#[test]
fn bulk_rechecks_each_item_and_honors_cancellation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    for name in ["a", "b", "c"] {
        project(&root.join(name));
    }
    let items = artifacts(root);
    let cancel = AtomicBool::new(false);
    let results = clean(
        &Request {
            candidates: &items,
            method: Method::Permanent,
            include_check: false,
            options: &Default::default(),
            log: None,
        },
        &cancel,
        |row| {
            if row.done() {
                fs::write(items[1].path.join("added"), "new").unwrap();
            } else {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert_eq!(results.len(), 3);
    assert!(results[0].done());
    assert_eq!(results[0].logical_bytes, 6);
    assert!(results[1].skipped && items[1].path.join("added").exists());
    assert!(results[2].error.as_ref().unwrap().contains("cancelled") && items[2].path.exists());
}

#[test]
fn nested_python_cache_is_rechecked_from_its_owning_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir_all(root.join("src/__pycache__")).unwrap();
    for path in [
        "pyproject.toml",
        "src/a.py",
        "src/__pycache__/a.cpython-312.pyc",
    ] {
        fs::write(root.join(path), "x").unwrap();
    }
    let results = clean(
        &Request {
            candidates: &artifacts(root),
            method: Method::Permanent,
            include_check: false,
            options: &Default::default(),
            log: None,
        },
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(results[0].done(), "{results:?}");
    assert!(root.join("src/a.py").exists());
}

#[cfg(windows)]
#[test]
fn locked_file_is_reported_as_failure() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp = tempfile::tempdir().unwrap();
    project(temp.path());
    let items = artifacts(temp.path());
    let locked = items[0].path.join("debug/test");
    let _lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&locked)
        .unwrap();
    let results = clean(
        &Request {
            candidates: &items,
            method: Method::Permanent,
            include_check: false,
            options: &Default::default(),
            log: None,
        },
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(!results[0].done() && locked.exists());
}

#[test]
fn permanent_cleanup_unlinks_only_the_internal_link() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/keep.txt"), "safe").unwrap();
    fs::create_dir(root.join("node_modules")).unwrap();
    fs::write(root.join("package.json"), "{}").unwrap();
    fs::write(root.join("node_modules/.package-lock.json"), "{}").unwrap();
    let link = root.join("node_modules/dependency");
    #[cfg(windows)]
    {
        // Junctions work on ordinary Windows accounts without symlink privileges.
        // TEMP may use an 8.3 alias. Author the junction using the scan's
        // full path, since ambiguous aliases intentionally require review.
        let full = root.canonicalize().unwrap();
        let status = std::process::Command::new("cmd.exe")
            .current_dir(full.to_str().unwrap().trim_start_matches(r"\\?\"))
            .args([
                "/d",
                "/c",
                "mklink",
                "/J",
                "node_modules\\dependency",
                "src",
            ])
            .status()
            .unwrap();
        assert!(status.success());
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.canonicalize().unwrap().join("src"), &link).unwrap();
    assert!(link.join("keep.txt").exists());
    let items = artifacts(root);
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].classification,
        stackrinse_core::Classification::Rebuildable,
        "{}",
        items[0].reason
    );
    let results = clean(
        &Request {
            candidates: &items,
            method: Method::Permanent,
            include_check: false,
            options: &Default::default(),
            log: None,
        },
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(results[0].done(), "{results:?}");
    assert!(!root.join("node_modules").exists());
    assert_eq!(
        fs::read_to_string(root.join("src/keep.txt")).unwrap(),
        "safe"
    );
}
