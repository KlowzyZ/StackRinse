//! Isolated process-termination qualification. The test binary owns every slot.
use super::*;
use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
use stackrinse_core::recovery::{
    reconcile, Epoch, Review, Slot, State, JOURNAL_APPLICATION_ID, JOURNAL_SCHEMA, JOURNAL_VERSION,
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(30);
const EPOCH: Epoch = Epoch { scan: 1, policy: 1 };

struct Slots {
    original: PathBuf,
    vault: PathBuf,
    parents: [File; 2],
    _root: File,
}

impl Slots {
    fn open(root: &Path) -> io::Result<Self> {
        let root_handle = open(root, true, FILE_READ_ATTRIBUTES)?;
        if filesystem(&root_handle)? != "NTFS" {
            return Err(io::Error::other("recovery fixture requires NTFS"));
        }
        let source = root.join("original");
        let vault = root.join("quarantined");
        let parents = [relative::parent(&source)?, relative::parent(&vault)?];
        let volume = identity(&root_handle)?.0;
        if identity(&parents[0])?.0 != volume || identity(&parents[1])?.0 != volume {
            return Err(io::Error::other("fixture directory crossed a volume"));
        }
        for path in [root, source.as_path(), vault.as_path()] {
            for marker in [".git", "Cargo.toml", "package.json"] {
                match fs::symlink_metadata(path.join(marker)) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                    Ok(_) => {
                        return Err(io::Error::other("developer content is outside the fixture"))
                    }
                }
            }
        }
        Ok(Self {
            original: source.join(relative::NAME),
            vault: vault.join(relative::NAME),
            parents,
            _root: root_handle,
        })
    }

    fn observations(&self, expected: &str) -> io::Result<[Slot; 2]> {
        Ok([
            observe(&self.original, expected)?,
            observe(&self.vault, expected)?,
        ])
    }

    fn require_parents(&self, source: &str, vault: &str) -> io::Result<()> {
        let identities = self
            .parents
            .each_ref()
            .map(|parent| identity(parent).map(|id| format!("{id:?}")));
        let [a, b] = identities;
        if a? != source || b? != vault {
            return Err(io::Error::other("recorded directory identities changed"));
        }
        Ok(())
    }
}

fn observe(path: &Path, expected: &str) -> io::Result<Slot> {
    let file = match open_with_share(
        path,
        false,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_DELETE,
    ) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Slot::Missing),
        Err(_) => return Ok(Slot::Uncertain),
    };
    let mut bytes = [0; relative::CONTENT.len()];
    let matches = format!("{:?}", identity(&file)?) == expected
        && file.metadata()?.len() == bytes.len() as u64
        && (&file).read_exact(&mut bytes).is_ok()
        && bytes == relative::CONTENT;
    Ok(if matches {
        Slot::Matching
    } else {
        Slot::Uncertain
    })
}

fn writer_lease(root: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(root.join("fixture-writer.lock"))
}

fn append(db: &Connection, state: State) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO event(op,state,detail) VALUES ('operation', ?, 'owned NTFS fixture')",
        [state.to_string()],
    )?;
    Ok(())
}

fn reopen(root: &Path) -> Result<Connection, Box<dyn std::error::Error>> {
    let db = Connection::open_with_flags(
        root.join("operations.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    let application = db.pragma_query_value(None, "application_id", |row| row.get::<_, i64>(0))?;
    let version = db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
    if application != JOURNAL_APPLICATION_ID || version != JOURNAL_VERSION {
        return Err("unrecognized fixture journal format".into());
    }
    db.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    Ok(db)
}

fn state(db: &Connection) -> Result<State, Box<dyn std::error::Error>> {
    let order = db
        .prepare("SELECT state FROM event WHERE op='operation' ORDER BY seq")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut latest = None;
    for raw in order {
        let next: State = raw.parse()?;
        if !next.can_follow(latest) {
            return Err("invalid fixture event history".into());
        }
        latest = Some(next);
    }
    latest.ok_or_else(|| "no committed operation".into())
}

fn checkpoint(root: &Path, object: &str) -> io::Result<()> {
    println!(
        "STACKRINSE_NTFS_CHECKPOINT={}\t{object}",
        root.file_name().unwrap().to_string_lossy()
    );
    io::stdout().flush()?;
    // The parent terminates this disposable process. EOF allows it to exit.
    io::stdin().read_line(&mut String::new())?;
    Ok(())
}

#[test]
fn journal_worker() -> Result<(), Box<dyn std::error::Error>> {
    let Some(parent) = std::env::var_os("STACKRINSE_WINDOWS_RECOVERY_TEST_PARENT") else {
        return Ok(());
    };
    let stop = std::env::var("STACKRINSE_WINDOWS_RECOVERY_TEST_STOP")?;
    let fixture = tempfile::tempdir_in(parent)?;
    let root = fixture.path();
    let _lease = writer_lease(root)?;
    assert_eq!(writer_lease(root).unwrap_err().raw_os_error(), Some(32));
    fs::create_dir(root.join("original"))?;
    fs::create_dir(root.join("quarantined"))?;
    let slots = Slots::open(root)?;
    fs::write(&slots.original, relative::CONTENT)?;
    let file = open(
        &slots.original,
        false,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | DELETE | SYNCHRONIZE,
    )?;
    let object = format!("{:?}", identity(&file)?);
    let source_id = format!("{:?}", identity(&slots.parents[0])?);
    let vault_id = format!("{:?}", identity(&slots.parents[1])?);
    let mut db = Connection::open(root.join("operations.sqlite3"))?;
    db.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    db.execute_batch(JOURNAL_SCHEMA)?;
    let now = Instant::now();
    let approval = Review::new(object.clone(), EPOCH, now).approve();
    if stop == "approval" {
        checkpoint(root, &object)?;
        return Ok(());
    }
    {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        assert_eq!(approval.consume(EPOCH, false, Instant::now(), TTL)?, object);
        tx.execute(
            "INSERT INTO item VALUES ('operation', 'plan', 'scan', 1, 1, 2, '1', 30000, ?, ?, ?, ?, ?, ?, 'synthetic file', 'NTFS fixture')",
            params![slots.original.to_str(), slots.vault.to_str(), source_id, vault_id, object, relative::CONTENT.len() as i64],
        )?;
        append(&tx, State::Authorized)?;
        tx.commit()?;
    }
    if stop == "authorized" {
        checkpoint(root, &object)?;
        return Ok(());
    }
    {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        append(&tx, State::MoveIntent)?;
        if stop == "intent_uncommitted" {
            checkpoint(root, &object)?;
            return Ok(());
        }
        tx.commit()?;
    }
    if stop != "move_intent" {
        slots.require_parents(&source_id, &vault_id)?;
        assert_eq!(
            slots.observations(&object)?,
            [Slot::Matching, Slot::Missing]
        );
        let current = if stop == "revoked_after_intent" {
            Epoch {
                policy: EPOCH.policy + 1,
                ..EPOCH
            }
        } else {
            EPOCH
        };
        let check_time = if stop == "expired_after_intent" {
            now + TTL
        } else {
            Instant::now()
        };
        if current != EPOCH || check_time.duration_since(now) >= TTL {
            append(&db, State::Interrupted)?;
            checkpoint(root, &object)?;
            return Ok(());
        }
        relative::rename(&file, &slots.parents[1])?;
    }
    if stop == "reconcile_uncommitted" {
        drop(file);
        drop(slots);
        drop(db);
        let slots = Slots::open(root)?;
        slots.require_parents(&source_id, &vault_id)?;
        let mut db = reopen(root)?;
        let [original, vault] = slots.observations(&object)?;
        let decision = reconcile(state(&db)?, original, vault).ok_or("no pending operation")?;
        assert_eq!(decision, State::Quarantined);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        append(&tx, decision)?;
        checkpoint(root, &object)?;
        return Ok(());
    }
    if matches!(stop.as_str(), "move_verified" | "move_completed") || stop.starts_with("restore") {
        assert_eq!(
            slots.observations(&object)?,
            [Slot::Missing, Slot::Matching]
        );
    }
    if stop == "move_completed" || stop.starts_with("restore") {
        append(&db, State::Quarantined)?;
    }
    if stop.starts_with("restore") {
        let reviewed = Instant::now();
        let restore = Review::new(object.clone(), EPOCH, reviewed).approve();
        assert_eq!(restore.consume(EPOCH, false, Instant::now(), TTL)?, object);
        append(&db, State::RestoreIntent)?;
        if stop != "restore_intent" {
            slots.require_parents(&source_id, &vault_id)?;
            assert_eq!(
                slots.observations(&object)?,
                [Slot::Missing, Slot::Matching]
            );
            assert!(reviewed.elapsed() < TTL, "restoration expired after intent");
            relative::rename(&file, &slots.parents[0])?;
        }
        if matches!(stop.as_str(), "restore_verified" | "restore_completed") {
            assert_eq!(
                slots.observations(&object)?,
                [Slot::Matching, Slot::Missing]
            );
        }
        if stop == "restore_completed" {
            append(&db, State::Restored)?;
        }
    }
    checkpoint(root, &object)?;
    Ok(())
}

pub(super) fn terminate_at(
    command: &mut Command,
    marker: &'static str,
) -> Result<String, Box<dyn std::error::Error>> {
    let mut worker = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let output = worker.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    let capture = std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Some(data) = line.strip_prefix(marker) {
                let _ = send.send(data.to_owned());
                break;
            }
        }
    });
    let checkpoint = receive.recv_timeout(Duration::from_secs(15));
    let termination = worker.kill();
    let status = worker.wait()?;
    capture.join().unwrap();
    let data = checkpoint?;
    termination?;
    assert!(!status.success());
    Ok(data)
}

fn run_worker(parent: &Path, stop: &str) -> Result<(PathBuf, String), Box<dyn std::error::Error>> {
    let data = terminate_at(
        Command::new(std::env::current_exe()?)
            .args(["--exact", "interruption::journal_worker", "--nocapture"])
            .env("STACKRINSE_WINDOWS_RECOVERY_TEST_PARENT", parent)
            .env("STACKRINSE_WINDOWS_RECOVERY_TEST_STOP", stop),
        "STACKRINSE_NTFS_CHECKPOINT=",
    )?;
    let (component, identity) = data.split_once('\t').ok_or("missing fixture identity")?;
    assert!(
        component.starts_with(".tmp")
            && matches!(
                Path::new(component)
                    .components()
                    .collect::<Vec<_>>()
                    .as_slice(),
                [std::path::Component::Normal(_)]
            )
    );
    Ok((parent.join(component), identity.to_owned()))
}

#[test]
fn reconciles_ntfs_intents_after_windows_process_termination(
) -> Result<(), Box<dyn std::error::Error>> {
    use State::*;
    let root = match std::env::var_os("STACKRINSE_VHD_FIXTURE_ROOT") {
        Some(volume) => tempfile::tempdir_in(volume)?,
        None => tempfile::tempdir()?,
    };
    for (stop, recorded, decision, observation) in [
        ("approval", None, None, [Slot::Matching, Slot::Missing]),
        (
            "authorized",
            Some(Authorized),
            Some(Interrupted),
            [Slot::Matching, Slot::Missing],
        ),
        (
            "intent_uncommitted",
            Some(Authorized),
            Some(Interrupted),
            [Slot::Matching, Slot::Missing],
        ),
        (
            "revoked_after_intent",
            Some(Interrupted),
            None,
            [Slot::Matching, Slot::Missing],
        ),
        (
            "expired_after_intent",
            Some(Interrupted),
            None,
            [Slot::Matching, Slot::Missing],
        ),
        (
            "reconcile_uncommitted",
            Some(MoveIntent),
            Some(Quarantined),
            [Slot::Missing, Slot::Matching],
        ),
        (
            "move_intent",
            Some(MoveIntent),
            Some(Interrupted),
            [Slot::Matching, Slot::Missing],
        ),
        (
            "move_moved",
            Some(MoveIntent),
            Some(Quarantined),
            [Slot::Missing, Slot::Matching],
        ),
        (
            "move_verified",
            Some(MoveIntent),
            Some(Quarantined),
            [Slot::Missing, Slot::Matching],
        ),
        (
            "move_completed",
            Some(Quarantined),
            None,
            [Slot::Missing, Slot::Matching],
        ),
        (
            "restore_intent",
            Some(RestoreIntent),
            Some(RestoreInterrupted),
            [Slot::Missing, Slot::Matching],
        ),
        (
            "restore_moved",
            Some(RestoreIntent),
            Some(Restored),
            [Slot::Matching, Slot::Missing],
        ),
        (
            "restore_verified",
            Some(RestoreIntent),
            Some(Restored),
            [Slot::Matching, Slot::Missing],
        ),
        (
            "restore_completed",
            Some(Restored),
            None,
            [Slot::Matching, Slot::Missing],
        ),
    ] {
        let (directory, id) = run_worker(root.path(), stop)?;
        let _lease = writer_lease(&directory)?;
        let slots = Slots::open(&directory)?;
        let mut db = reopen(&directory)?;
        assert_eq!(
            db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0))?,
            "ok"
        );
        assert!(!db.prepare("PRAGMA foreign_key_check")?.exists([])?);
        let observed = slots.observations(&id)?;
        assert_eq!(observed, observation, "{stop}");
        if let Some(recorded) = recorded {
            let (source, vault, journal_id): (String, String, String) = db.query_row(
                "SELECT source_parent, vault_parent, identity FROM item WHERE op='operation'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            assert_eq!(journal_id, id);
            slots.require_parents(&source, &vault)?;
            assert_eq!(state(&db)?, recorded);
            assert_eq!(reconcile(recorded, observed[0], observed[1]), decision);
            if let Some(decision) = decision {
                let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                assert!(decision.can_follow(Some(recorded)));
                append(&tx, decision)?;
                assert_eq!(state(&tx)?, decision);
                tx.commit()?;
            }
            drop(db);
            let reopened = reopen(&directory)?;
            assert_eq!(state(&reopened)?, decision.unwrap_or(recorded));
        } else {
            assert_eq!(
                db.query_row("SELECT count(*) FROM item", [], |row| row.get::<_, i64>(0))?,
                0
            );
            assert!(state(&db).is_err());
        }
        assert_eq!(
            slots.observations(&id)?,
            observation,
            "reconciliation moved a fixture at {stop}"
        );
        eprintln!("Windows terminated the {stop} fixture. Verified identity, contents, and reopened journal.");
    }
    Ok(())
}
