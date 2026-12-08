use super::*;

fn perform(fixture: &Fixture, direction: Direction) -> Result<Vec<Progress>> {
    fixture.execute(
        fixture
            .review(direction, &ScanOptions::default())?
            .approve(),
        || {},
        || {},
    )
}

fn completed(events: &[Progress], expected: State) {
    assert_eq!(
        events.last().expect("outcome event").journal_state,
        expected
    );
}

fn export_evidence(
    fixture: &Fixture,
    journal_name: &str,
    progress_name: &str,
    progress: &[Progress],
) -> Result<()> {
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
    {
        return Ok(());
    }
    let runner =
        PathBuf::from(std::env::var_os("RUNNER_TEMP").ok_or("missing disposable runner temp")?)
            .canonicalize()?;
    let _runner = Ancestors::open(&runner)?;
    let output = runner.join("stage10-evidence");
    match fs::create_dir(&output) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let _output = directory(&output)?;
    let kind = if std::env::var_os("STACKRINSE_VHD_FIXTURE_ROOT").is_some() {
        "vhd"
    } else {
        "runner"
    };
    let group = output.join(kind);
    match fs::create_dir(&group) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error.into()),
    }
    let _group = directory(&group)?;
    let create = |name| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(group.join(name))
    };
    let mut source = open(&fixture.db_path(), false, READ_ACCESS)?;
    if identity(&source)? != fixture.journal_id {
        return Err("journal export identity changed".into());
    }
    io::copy(&mut source, &mut create(journal_name)?)?;
    create(progress_name)?.write_all(&serde_json::to_vec_pretty(progress)?)?;
    Ok(())
}

#[test]
#[ignore = "requires CPython 3.12 and disposable NTFS qualification"]
fn generated_round_trip_and_conflict() -> Result<()> {
    let fixture = Fixture::create()?;
    let original = fs::read(fixture.original())?;
    let project = fixture.root.join(PROJECT);
    let lease = fixture.lease()?;
    assert_eq!(fixture.lease().unwrap_err().raw_os_error(), Some(32));
    drop(lease);
    let inside = fixture.root.join(VAULT).join("nested");
    fs::create_dir(&inside)?;
    assert!(fixture.vault_selection(&inside)?);
    assert!(fixture.vault_selection(&fixture.root.join(VAULT))?);
    assert!(!fixture.vault_selection(&project)?);
    assert!(fixture
        .vault_selection(fixture.root.parent().unwrap())
        .is_err());

    let progress = fixture.execute(
        fixture
            .review(Direction::Move, &ScanOptions::default())?
            .approve(),
        || {
            let result = fs::rename(&project, fixture.root.join("relocated"));
            assert!(matches!(result.unwrap_err().raw_os_error(), Some(5 | 32)));
        },
        || {},
    )?;
    completed(&progress, State::Quarantined);
    assert_eq!(
        progress.last().unwrap().logical_bytes_moved,
        original.len() as u64
    );
    assert_eq!(fixture.observations(), [Slot::Missing, Slot::Matching]);
    export_evidence(&fixture, JOURNAL, "quarantine-progress.json", &progress)?;
    fs::write(fixture.original(), b"Unrelated restore conflict")?;
    completed(
        &perform(&fixture, Direction::Restore)?,
        State::RestoreRefused,
    );
    assert_eq!(fs::read(fixture.original())?, b"Unrelated restore conflict");
    assert_eq!(fs::read(fixture.quarantined())?, original);
    fs::remove_file(fixture.original())?;
    let progress = perform(&fixture, Direction::Restore)?;
    completed(&progress, State::Restored);
    assert_eq!(fixture.observations(), [Slot::Matching, Slot::Missing]);
    assert_eq!(fs::read(fixture.original())?, original);
    assert_eq!(latest(&*fixture.journal()?)?, Some(State::Restored));
    export_evidence(
        &fixture,
        "restored.sqlite3",
        "restore-progress.json",
        &progress,
    )?;
    Ok(())
}

#[test]
#[ignore = "requires CPython 3.12 and disposable NTFS qualification"]
fn generated_refuses_unowned_files_or_changed_namespace() -> Result<()> {
    for scenario in [
        "changed payload",
        "changed source",
        "untracked content",
        "nested project",
        "hard link",
        "alternate stream",
        "replaced source",
        "replaced vault",
        "junction",
        "Git tracked",
        "open writer",
    ] {
        let fixture = Fixture::create()?;
        let approval = fixture
            .review(Direction::Move, &ScanOptions::default())?
            .approve();
        let original = fixture.original();
        let project = fixture.root.join(PROJECT);
        let vault = fixture.root.join(VAULT);
        let mut writer = None;
        match scenario {
            "changed payload" => {
                let mut bytes = fs::read(&original)?;
                let last = bytes.last_mut().unwrap();
                *last ^= 1;
                fs::write(&original, bytes)?;
            }
            "changed source" => fs::write(project.join(SOURCE), b"new source")?,
            "untracked content" => fs::write(original.with_file_name("user-created.txt"), b"keep")?,
            "nested project" => {
                let nested = project.join(CACHE).join("nested");
                fs::create_dir(&nested)?;
                fs::write(nested.join("pyproject.toml"), b"[project]")?;
            }
            "hard link" => fs::hard_link(&original, fixture.root.join("hardlink"))?,
            "alternate stream" => {
                let mut named_stream = original.as_os_str().to_os_string();
                named_stream.push(":notes");
                fs::write(named_stream, b"valuable stream")?;
            }
            "replaced source" => {
                fs::rename(&original, fixture.root.join("old.pyc"))?;
                fs::copy(fixture.root.join("old.pyc"), &original)?;
            }
            "replaced vault" => {
                let relocated = fixture.root.join("renamed-vault");
                fs::rename(&vault, &relocated)?;
                fs::create_dir(&vault)?;
                assert!(fixture.vault_selection(&relocated)?);
                assert!(!fixture.vault_selection(&vault)?);
            }
            "junction" => {
                fs::rename(&vault, fixture.root.join("renamed-vault"))?;
                let result = Command::new("cmd.exe")
                    .current_dir(&fixture.root)
                    .args(["/d", "/c", "mklink", "/J", VAULT, "renamed-vault"])
                    .output()?;
                assert!(result.status.success(), "{result:?}");
                assert!(fixture.vault_selection(&vault).is_err());
            }
            "Git tracked" => {
                let git = |args: &[&str]| -> Result<()> {
                    run_tool(
                        tool("STACKRINSE_STAGE10_GIT", &project)?
                            .env("GIT_CONFIG_NOSYSTEM", "1")
                            .env("GIT_CONFIG_GLOBAL", fixture.root.join("unused.gitconfig"))
                            .arg("--git-dir")
                            .arg(project.join(".git"))
                            .arg("--work-tree")
                            .arg(&project)
                            .args(args),
                    )?;
                    Ok(())
                };
                git(&["init", "-q", "--template="])?;
                git(&[
                    "add",
                    "--force",
                    "--",
                    "__pycache__/fixture.cpython-312.pyc",
                ])?;
                assert!(fixture
                    .review(Direction::Move, &ScanOptions::default())
                    .is_err());
            }
            "open writer" => {
                writer = Some(
                    OpenOptions::new()
                        .write(true)
                        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                        .open(&original)?,
                )
            }
            _ => unreachable!(),
        }
        completed(&fixture.execute(approval, || {}, || {})?, State::Refused);
        assert!(original.exists(), "{scenario}");
        assert!(missing(&fixture.quarantined())?, "{scenario}");
        drop(writer);
        eprintln!("Verified generated fixture refusal: {scenario}");
    }
    Ok(())
}

#[test]
#[ignore = "requires CPython 3.12 and disposable NTFS qualification"]
fn generated_authorization_cancellation_and_journal_refusal() -> Result<()> {
    let fixture = Fixture::create()?;
    let options = ScanOptions::default();
    assert!(fixture
        .review(
            Direction::Move,
            &ScanOptions {
                protected_projects: vec![fixture.root.join(PROJECT)],
                ..options.clone()
            }
        )
        .is_err());
    assert!(fixture
        .review(
            Direction::Move,
            &ScanOptions {
                exclusions: vec![PathBuf::from(CACHE)],
                ..options.clone()
            }
        )
        .is_err());
    let stale = fixture.review(Direction::Move, &options)?.approve();
    fixture.epoch.lock().unwrap().policy += 1;
    assert!(fixture.execute(stale, || {}, || {}).is_err());
    let expired = fixture
        .prepare(Direction::Move, &options, Instant::now() - TTL)?
        .approve();
    assert!(fixture.execute(expired, || {}, || {}).is_err());
    assert!(latest(&*fixture.journal()?)?.is_none());
    let approval = fixture.review(Direction::Move, &options)?.approve();
    completed(
        &fixture.execute(
            approval,
            || fixture.cancelled.store(true, Ordering::Release),
            || {},
        )?,
        State::Interrupted,
    );
    assert_eq!(fixture.observations(), [Slot::Matching, Slot::Missing]);

    let revoked = Fixture::create()?;
    let approval = revoked.review(Direction::Move, &options)?.approve();
    completed(
        &revoked.execute(
            approval,
            || revoked.epoch.lock().unwrap().policy += 1,
            || {},
        )?,
        State::Interrupted,
    );
    assert_eq!(revoked.observations(), [Slot::Matching, Slot::Missing]);

    let corrupted = Fixture::create()?;
    let approval = corrupted.review(Direction::Move, &options)?.approve();
    corrupted
        .journal()?
        .execute("UPDATE fixture_registration SET evidence='invalid'", [])?;
    assert!(corrupted.execute(approval, || {}, || {}).is_err());
    assert_eq!(corrupted.observations(), [Slot::Matching, Slot::Missing]);

    let invalid = Fixture::create()?;
    completed(&perform(&invalid, Direction::Move)?, State::Quarantined);
    invalid.journal()?.execute(
        "INSERT INTO event(op,state,detail) VALUES (?, 'restored', 'no restore intent')",
        [OPERATION],
    )?;
    assert!(perform(&invalid, Direction::Restore).is_err());
    assert_eq!(invalid.observations(), [Slot::Missing, Slot::Matching]);
    Ok(())
}

#[test]
#[ignore = "requires CPython 3.12 and disposable NTFS qualification"]
fn generated_late_collision_preserves_both_slots() -> Result<()> {
    let fixture = Fixture::create()?;
    let original = fs::read(fixture.original())?;
    let approval = fixture
        .review(Direction::Move, &ScanOptions::default())?
        .approve();
    let progress = fixture.execute(
        approval,
        || {
            fs::write(fixture.quarantined(), b"Late occupied destination").unwrap();
        },
        || {},
    )?;
    completed(&progress, State::Ambiguous);
    assert_eq!(fs::read(fixture.original())?, original);
    assert_eq!(
        fs::read(fixture.quarantined())?,
        b"Late occupied destination"
    );
    assert!(perform(&fixture, Direction::Restore).is_err());
    Ok(())
}

const GENERATED_CHECKPOINT: &str = "STACKRINSE_GENERATED_CHECKPOINT=";

#[test]
fn generated_worker() -> Result<()> {
    let Some(stop) = std::env::var_os("STACKRINSE_STAGE10_TEST_STOP") else {
        return Ok(());
    };
    let fixture = Fixture::create()?;
    let stop = stop.to_str().ok_or("invalid checkpoint")?;
    let direction = if stop == "restore_moved" {
        completed(&perform(&fixture, Direction::Move)?, State::Quarantined);
        Direction::Restore
    } else {
        Direction::Move
    };
    let checkpoint = || {
        use std::io::Write;
        let root = fixture.root.file_name().unwrap().to_str().unwrap();
        let evidence = serde_json::to_string(&(&fixture.registration, fixture.journal_id)).unwrap();
        println!("{GENERATED_CHECKPOINT}{root}\t{evidence}");
        io::stdout().flush().unwrap();
        io::stdin().read_line(&mut String::new()).unwrap();
    };
    let approval = fixture
        .review(direction, &ScanOptions::default())?
        .approve();
    fixture.execute(
        approval,
        || {
            if stop == "move_intent" {
                checkpoint();
            }
        },
        || {
            if matches!(stop, "move_moved" | "restore_moved") {
                checkpoint();
            }
        },
    )?;
    Ok(())
}

#[test]
#[ignore = "requires CPython 3.12 and disposable NTFS qualification"]
fn generated_process_termination_reconciles_and_never_moves() -> Result<()> {
    let parent = match std::env::var_os("STACKRINSE_VHD_FIXTURE_ROOT") {
        Some(volume) => tempfile::tempdir_in(volume)?,
        None => tempfile::tempdir()?,
    };
    for (stop, intent, expected, slots) in [
        (
            "move_intent",
            State::MoveIntent,
            State::Interrupted,
            [Slot::Matching, Slot::Missing],
        ),
        (
            "move_moved",
            State::MoveIntent,
            State::Quarantined,
            [Slot::Missing, Slot::Matching],
        ),
        (
            "restore_moved",
            State::RestoreIntent,
            State::Restored,
            [Slot::Matching, Slot::Missing],
        ),
    ] {
        let receipt = super::super::interruption::terminate_at(
            Command::new(std::env::current_exe()?)
                .args([
                    "--exact",
                    "generated::cases::generated_worker",
                    "--nocapture",
                ])
                .env("STACKRINSE_STAGE10_TEST_PARENT", parent.path())
                .env("STACKRINSE_STAGE10_TEST_STOP", stop),
            GENERATED_CHECKPOINT,
        )?;
        let (name, evidence) = receipt
            .split_once('\t')
            .ok_or("invalid child's checkpoint")?;
        if !name.starts_with(".tmp")
            || !matches!(
                Path::new(name).components().collect::<Vec<_>>().as_slice(),
                [Component::Normal(_)]
            )
        {
            return Err("child did not report a fixture component".into());
        }
        let (expected_registration, journal_id): (Registration, Id) =
            serde_json::from_str(evidence)?;
        let root = parent.path().join(name).canonicalize()?;
        let project = root.join(PROJECT);
        let original_parent = project.join(CACHE);
        let vault_parent = root.join(VAULT);
        let pins = [
            directory(&root)?,
            directory(&project)?,
            directory(&original_parent)?,
            directory(&vault_parent)?,
        ];
        assert_eq!(identity(pins[0].leaf())?, expected_registration.root);
        assert_eq!(identity(pins[1].leaf())?, expected_registration.project);
        assert_eq!(
            identity(pins[2].leaf())?,
            expected_registration.source_parent
        );
        assert_eq!(identity(pins[3].leaf())?, expected_registration.vault);
        let original = original_parent.join(BYTECODE);
        let vault = vault_parent.join(BYTECODE);
        let mut db = read_registration(
            open_fixture_journal(&root.join(JOURNAL), journal_id)?,
            &expected_registration,
        )?;
        let item: (String, String, String, i64) = db.query_row(
            "SELECT original,destination,identity,bytes FROM item WHERE op=?",
            [OPERATION],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        assert_eq!(Path::new(&item.0), original);
        assert_eq!(Path::new(&item.1), vault);
        assert_eq!(item.2, format!("{:?}", expected_registration.artifact.id));
        assert_eq!(u64::try_from(item.3)?, expected_registration.artifact.size);
        let observe =
            || [&original, &vault].map(|path| observe_slot(path, &expected_registration.artifact));
        let observed = observe();
        assert_eq!(observed, slots);
        assert_eq!(latest(&db)?, Some(intent));
        let decision =
            reconcile(intent, observed[0], observed[1]).ok_or("missing reconciliation result")?;
        assert_eq!(decision, expected);
        record(
            &mut db,
            decision,
            "reopened after process termination and verified identity and SHA-256",
        )?;
        assert_eq!(observe(), slots);
        println!("Terminated generated CPython fixture at {stop}. Reopened journal and verified {expected} without retrying movement.");
    }
    Ok(())
}
