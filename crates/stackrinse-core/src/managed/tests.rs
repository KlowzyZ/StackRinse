use super::*;
use crate::recovery::State;

fn open_case(scope: &str) -> Area {
    Area::open_area(fixture_volume().unwrap(), scope).unwrap()
}

fn approved(area: &Area, action: Action, ids: &[usize]) -> Approved<Selection> {
    make_review(area.prepare(action, ids.to_vec()).unwrap()).approve()
}

fn run(area: &Area, plan: Approved<Selection>) -> Vec<Update> {
    let mut progress = Vec::new();
    area.execute(plan, &AtomicBool::new(false), |update| {
        progress.push(update)
    })
    .unwrap();
    progress
}

#[test]
#[ignore = "requires a disposable hosted NTFS VHD and CPython"]
fn cancellation_persists_completed_items_and_restoration_refuses_collision() {
    let scope = "stage11-batch-cancel";
    let area = open_case(scope);
    assert_eq!(area.scan().unwrap().len(), 2);
    let plan = approved(&area, Action::Quarantine, &[0, 1]);
    let cancel = AtomicBool::new(false);
    let mut progress = Vec::new();
    area.execute(plan, &cancel, |entry| {
        if entry.completed == 1 {
            cancel.store(true, Ordering::Release);
        }
        progress.push(entry);
    })
    .unwrap();
    assert_eq!(progress.last().unwrap().remaining, 1);
    drop(area);

    let area = open_case(scope);
    let rows = area.view().unwrap();
    assert_eq!(rows[0].state, "quarantined");
    assert_eq!(rows[1].state, "available");
    let plan = approved(&area, Action::Restore, &[0]);
    fs::write(&rows[0].original, b"disposable unrelated content").unwrap();
    assert_eq!(run(&area, plan).last().unwrap().refused, 1);
    assert_eq!(
        fs::read(&rows[0].original).unwrap(),
        b"disposable unrelated content"
    );
    assert_eq!(
        fixture::observe_slot(&rows[0].vault, &area.members[0].registration.artifact),
        Slot::Matching
    );
    fs::remove_file(&rows[0].original).unwrap();
    assert_eq!(
        run(&area, approved(&area, Action::Restore, &[0]))
            .last()
            .unwrap()
            .completed,
        1
    );
    let row = area.view().unwrap().remove(0);
    assert_eq!(row.state, "restored");
    assert_eq!(
        fixture::observe_slot(&row.original, &area.members[0].registration.artifact),
        Slot::Matching
    );
}

#[test]
#[ignore = "requires a disposable hosted NTFS VHD and CPython"]
fn scanner_refuses_ancestor_and_nested_vault_and_renamed_or_corrupt_enrollment() {
    let scope = "stage11-vault-guard";
    let area = open_case(scope);
    let vault = area.root.join(VAULT);
    // A project-shaped child would be detected by the ordinary project scanner.
    let hidden = vault.join("unrelated-project");
    fs::create_dir(&hidden).unwrap();
    fs::write(hidden.join("Cargo.toml"), "[package]\nname='hidden'").unwrap();
    fs::create_dir(hidden.join("target")).unwrap();
    fs::write(hidden.join("target/.rustc_info.json"), b"{}").unwrap();
    assert!(crate::scan(
        std::slice::from_ref(&hidden),
        &ScanOptions::default(),
        &AtomicBool::new(false),
        |_| {}
    )
    .unwrap()
    .projects
    .iter()
    .any(|p| p.name == "unrelated-project"));
    for root in [vault.clone(), hidden] {
        assert!(crate::scanner::scan_with_vault(
            &[root],
            &ScanOptions::default(),
            &AtomicBool::new(false),
            area.enrollment.vault
        )
        .is_err());
    }
    assert_eq!(area.scan().unwrap().len(), 2);

    let root = area.root.clone();
    let volume = area.volume.clone();
    let vault_id = area.enrollment.vault;
    drop(area);
    let renamed = root.join("renamed-vault");
    fs::rename(&vault, &renamed).unwrap();
    assert!(crate::scanner::scan_with_vault(
        &[renamed.clone()],
        &ScanOptions::default(),
        &AtomicBool::new(false),
        vault_id
    )
    .is_err());
    fs::create_dir(&vault).unwrap();
    assert!(Area::open_area(volume.clone(), scope).is_err());
    assert!(renamed
        .join("unrelated-project/target/.rustc_info.json")
        .is_file());
    fs::remove_dir(&vault).unwrap();
    fs::rename(&renamed, &vault).unwrap();
    fs::write(root.join(ENROLLMENT), b"malformed registration").unwrap();
    assert!(Area::open_area(volume, scope).is_err());
    assert!(vault
        .join("unrelated-project/target/.rustc_info.json")
        .is_file());
}

#[test]
#[ignore = "requires a disposable hosted NTFS VHD and CPython"]
fn bulk_removal_has_no_wait_and_requires_each_custody_checkpoint() {
    let area = open_case("stage11-explicit-bulk-removal");
    assert!(area.prepare(Action::Remove, vec![0, 1]).is_err());
    assert_eq!(
        run(&area, approved(&area, Action::Quarantine, &[0, 1]))
            .last()
            .unwrap()
            .completed,
        2
    );

    // The timestamp documents custody. Even a future clock reading imposes no wait.
    let db = area.members[0].journal().unwrap();
    assert_eq!(
        db.execute("UPDATE quarantine_clock SET recorded_ms=?", [i64::MAX])
            .unwrap(),
        1
    );
    assert!(area.prepare(Action::Remove, vec![0, 1]).is_ok());
    assert_eq!(
        db.execute("UPDATE quarantine_clock SET recorded_ms=?", ["invalid"])
            .unwrap(),
        1
    );
    assert!(area.prepare(Action::Remove, vec![0, 1]).is_err());
    assert_eq!(area.view().unwrap()[0].actions, [Action::Restore]);
    db.execute("UPDATE quarantine_clock SET recorded_ms=?", [i64::MAX])
        .unwrap();

    // Each member still needs its own committed custody record. Preparing a plan moves nothing.
    let db = area.members[1].journal().unwrap();
    let checkpoint: (i64, i64) = db
        .query_row(
            "SELECT event, recorded_ms FROM quarantine_clock",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(db.execute("DELETE FROM quarantine_clock", []).unwrap(), 1);
    assert!(area.prepare(Action::Remove, vec![0, 1]).is_err());
    assert_eq!(area.view().unwrap()[1].actions, [Action::Restore]);
    for member in &area.members {
        assert_eq!(
            fixture::observe_slot(&member.quarantined(), &member.registration.artifact),
            Slot::Matching
        );
    }
    db.execute(
        "INSERT INTO quarantine_clock VALUES (?, ?)",
        [checkpoint.0, checkpoint.1],
    )
    .unwrap();
    let progress = run(&area, approved(&area, Action::Remove, &[0, 1]));
    assert_eq!(progress.last().unwrap().completed, 2);
    assert!(area
        .view()
        .unwrap()
        .iter()
        .all(|row| row.state == "removed"));
}

#[test]
#[ignore = "requires a disposable hosted NTFS VHD and CPython"]
fn removal_refuses_replaced_bytes_revocation_and_unresolved_records() {
    let area = open_case("stage11-removal-refusal");
    assert_eq!(
        run(&area, approved(&area, Action::Quarantine, &[0, 1]))
            .last()
            .unwrap()
            .completed,
        2
    );
    let selection = approved(&area, Action::Remove, &[0]);
    let vault = area.members[0].quarantined();
    let saved = vault.with_file_name("preserve-original");
    fs::rename(&vault, &saved).unwrap();
    fs::write(&vault, b"replacement with different identity").unwrap();
    assert_eq!(run(&area, selection).last().unwrap().refused, 1);
    assert_eq!(
        fs::read(&vault).unwrap(),
        b"replacement with different identity"
    );
    assert_eq!(
        fixture::observe_slot(&saved, &area.members[0].registration.artifact),
        Slot::Matching
    );
    let selection = approved(&area, Action::Remove, &[1]);
    fs::write(area.root.join("revoked"), b"qualification revocation").unwrap();
    assert_eq!(run(&area, selection).last().unwrap().failed, 1);
    let suspect = area.members[1].quarantined();
    assert_eq!(
        fixture::observe_slot(&suspect, &area.members[1].registration.artifact),
        Slot::Matching
    );
    fs::remove_file(area.root.join("revoked")).unwrap();
    let cancel = AtomicBool::new(false);
    area.execute(approved(&area, Action::Remove, &[1]), &cancel, |update| {
        if update.state == "remove_intent" {
            cancel.store(true, Ordering::Release);
        }
    })
    .unwrap();
    let records = area.view().unwrap();
    assert_eq!(records[1].state, "remove_refused");
    assert_eq!(records[1].actions, [Action::Restore]);
    assert_eq!(
        fixture::observe_slot(&suspect, &area.members[1].registration.artifact),
        Slot::Matching
    );
    let mut db = area.members[1].journal().unwrap();
    record(
        &mut db,
        State::RestoreIntent,
        "fixture interrupted before verification",
    )
    .unwrap();
    record(&mut db, State::Ambiguous, "fixture evidence disagreed").unwrap();
    assert!(area.unresolved().unwrap());
    assert!(area
        .view()
        .unwrap()
        .iter()
        .all(|item| !item.actions.contains(&Action::Remove)));
}

const CHECKPOINT: &str = "STACKRINSE_MANAGED_REMOVE_CHECKPOINT";

pub(super) fn checkpoint(reference: &str) {
    if std::env::var(CHECKPOINT).as_deref() == Ok(reference) {
        println!("Managed checkpoint {reference}");
        io::stdout().flush().unwrap();
        let mut input = String::new();
        io::stdin().read_line(&mut input).unwrap();
    }
}

#[test]
#[ignore = "internal worker stopped by the parent qualification process"]
fn disposition_worker() {
    let marker = std::env::var(CHECKPOINT).unwrap_or_default();
    let scope = match marker.as_str() {
        "before-disposition" => "stage11-remove-before",
        "after-disposition" => "stage11-remove-after",
        _ => return,
    };
    let area = open_case(scope);
    run(&area, approved(&area, Action::Remove, &[1]));
}

#[test]
#[ignore = "requires a disposable hosted NTFS VHD and CPython"]
fn terminated_removal_is_ambiguous_before_and_after_native_disposition() {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::mpsc,
        time::Duration,
    };
    for (scope, marker, observed) in [
        (
            "stage11-remove-before",
            "before-disposition",
            Slot::Matching,
        ),
        ("stage11-remove-after", "after-disposition", Slot::Missing),
    ] {
        let area = open_case(scope);
        assert_eq!(
            run(&area, approved(&area, Action::Quarantine, &[1]))
                .last()
                .unwrap()
                .completed,
            1
        );
        let expected = area.members[1].registration.artifact.clone();
        drop(area);
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "managed::tests::disposition_worker",
                "--ignored",
                "--nocapture",
            ])
            .env(CHECKPOINT, marker)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (notify, reached) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let signal = format!("Managed checkpoint {marker}");
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if line == signal {
                    let _ = notify.send(());
                    break;
                }
            }
        });
        let signalled = reached.recv_timeout(Duration::from_secs(20));
        let _ = child.kill();
        let status = child.wait().unwrap();
        reader.join().unwrap();
        assert!(
            signalled.is_ok() && !status.success(),
            "worker did not stop at {marker}"
        );
        let area = open_case(scope);
        let row = &area.view().unwrap()[1];
        assert_eq!(row.state, "remove_ambiguous");
        assert!(row.actions.is_empty());
        assert_eq!(
            fixture::observe_slot(&row.original, &expected),
            Slot::Missing
        );
        assert_eq!(fixture::observe_slot(&row.vault, &expected), observed);
        eprintln!(
            "Stopped at {marker}, reopened and preserved the ambiguous record ({observed:?})."
        );
    }
}

#[test]
#[ignore = "requires the disposable Stage 12 ordinary projects"]
fn preexisting_project_bytecode_refuses_unsupported_provenance_and_changed_policy() {
    if std::env::var("STACKRINSE_STAGE12_PRACTICAL").as_deref() != Ok("1") {
        return;
    }
    let volume = fixture_volume().unwrap();
    let projects = volume.join(PRACTICAL_PROJECTS);
    let qualification = tempfile::tempdir_in(&volume).unwrap();
    let root = qualification.path().canonicalize().unwrap();
    for (case, expected) in [
        ("protected", "unprotected"),
        ("tracked", "Repository-managed"),
        ("modified", "does not reproduce"),
        ("changed-source", "does not reproduce"),
        ("unexpected", "mixed"),
        ("timestamp", "does not reproduce"),
        ("unchecked", "does not reproduce"),
    ] {
        let project = projects.join(case);
        let item = root.join(case);
        fs::create_dir(&item).unwrap();
        let cache = project.join("__pycache__/real_module.cpython-312.pyc");
        let original = fs::read(&cache).unwrap();
        let options = ScanOptions {
            protected_projects: if case == "protected" {
                vec![project.clone()]
            } else {
                vec![]
            },
            ..ScanOptions::default()
        };
        let vault = item.join("vault");
        let result = Fixture::enroll_project(item, vault.clone(), project, &options, None, None);
        let error = result
            .err()
            .unwrap_or_else(|| panic!("{case} unexpectedly enrolled"));
        assert!(error.to_string().contains(expected), "{case}: {error}");
        assert_eq!(fs::read(&cache).unwrap(), original);
        assert!(missing(&vault).unwrap());
        eprintln!("Refused ordinary {case} cache: {error}");
    }

    let scope = "stage12-policy-check";
    let area = Area::open_area_variant(volume, scope, true, &ScanOptions::default()).unwrap();
    let plan = approved(&area, Action::Quarantine, &[0]);
    let original = area.members[0].original();
    let expected = fs::read(&original).unwrap();
    let rule_changed = AtomicBool::new(false);
    let mut events = Vec::new();
    area.execute_with_policy(
        plan,
        &AtomicBool::new(false),
        |update| {
            if update.state == "move_intent" {
                rule_changed.store(true, Ordering::Release);
            }
            events.push(update);
        },
        || !rule_changed.load(Ordering::Acquire),
    )
    .unwrap();
    assert_eq!(events.last().unwrap().state, "interrupted");
    assert_eq!(fs::read(&original).unwrap(), expected);
    assert!(missing(&area.members[0].quarantined()).unwrap());

    // The source slot is absent in the vault state. A normal DOS-spelled
    // exclusion must still apply to its backend-generated verbatim spelling.
    let second = area.members[1].original();
    assert_eq!(
        run(&area, approved(&area, Action::Quarantine, &[1]))
            .last()
            .unwrap()
            .completed,
        1
    );
    let display = second.to_str().unwrap().strip_prefix(r"\\?\").unwrap();
    let options = ScanOptions {
        exclusions: vec![PathBuf::from(display)],
        ..ScanOptions::default()
    };
    assert!(area
        .prepare_with_options(Action::Restore, vec![1], &options)
        .is_err());
    assert!(area
        .prepare_with_options(Action::Remove, vec![1], &options)
        .is_err());
    assert_eq!(
        run(&area, approved(&area, Action::Restore, &[1]))
            .last()
            .unwrap()
            .completed,
        1
    );

    let path = projects.join("late");
    let item = root.join("late");
    fs::create_dir(&item).unwrap();
    let cache = path.join(CACHE);
    let leaf = cache.join("real_module.cpython-312.pyc");
    let evidence = ShellEvidence::capture(
        directory(&path).unwrap().leaf(),
        directory(&cache).unwrap().leaf(),
        &open(&path.join("real_module.py"), false, READ_ACCESS).unwrap(),
        &open(&leaf, false, READ_ACCESS).unwrap(),
    )
    .unwrap();
    let replaced = cache.join("held-original");
    fs::rename(&leaf, &replaced).unwrap();
    fs::copy(&replaced, &leaf).unwrap();
    let external_backup = root.join("saved-original.pyc");
    fs::rename(&replaced, &external_backup).unwrap();
    let result = Fixture::enroll_project(
        item.clone(),
        item.join("vault"),
        path.clone(),
        &ScanOptions::default(),
        Some(&evidence),
        None,
    );
    assert!(result
        .err()
        .unwrap()
        .to_string()
        .contains("changed after folder selection"));
    assert!(!item.join("vault").exists());
    let file = Fixture::enroll_project(
        item.clone(),
        item.join("vault"),
        path,
        &ScanOptions::default(),
        None,
        None,
    )
    .unwrap();
    let source = file.project_dir().join("real_module.py");
    let before = fs::read(file.original()).unwrap();
    let review = file
        .review(Direction::Move, &ScanOptions::default())
        .unwrap();
    fs::write(source, b"USER_CODE = 523").unwrap();
    let progress = file
        .execute_with_gate(review.approve(), || {}, || {}, |_| {}, || true)
        .unwrap();
    assert_eq!(progress.last().unwrap().journal_state, State::Refused);
    assert_eq!(fs::read(file.original()).unwrap(), before);
    assert!(missing(&file.quarantined()).unwrap());
}
