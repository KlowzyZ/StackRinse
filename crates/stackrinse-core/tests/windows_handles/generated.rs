//! Stage 10 qualification. Every executable operation is compiled into this test
//! binary only and targets fixed slots in a freshly created project the test owns.
use super::*;
use rusqlite::{params, Connection, OpenFlags, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use stackrinse_core::{
    recovery::{
        operation_outcome, reconcile, Approved, Epoch, Review, Slot, State, JOURNAL_APPLICATION_ID,
        JOURNAL_SCHEMA, JOURNAL_VERSION,
    },
    Classification, ScanOptions,
};
use std::{
    io::{Read, Seek, SeekFrom, Write},
    ops::{Deref, DerefMut},
    path::{Component, PathBuf, Prefix},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) const BYTECODE: &str = "fixture.cpython-312.pyc";
const SOURCE: &str = "fixture.py";
const CACHE: &str = "__pycache__";
const PROJECT: &str = "project";
const VAULT: &str = "quarantine";
const OPERATION: &str = "cpython-bytecode";
const JOURNAL: &str = "recovery-operations.sqlite3";
const SOURCE_BYTES: &[u8] = b"def fixture_value():\n    return 403\n";
const MAX_BYTES: u64 = 128 * 1024;
const TTL: Duration = Duration::from_secs(30);
const WRITE_ACCESS: u32 = FILE_READ_DATA | FILE_READ_ATTRIBUTES | DELETE | SYNCHRONIZE;
const READ_ACCESS: u32 = FILE_READ_DATA | FILE_READ_ATTRIBUTES;
const EVIDENCE: &str =
    "CPython 3.12 py_compile, checked hash, optimization 0, byte-for-byte regeneration";
type Fault = Box<dyn std::error::Error>;
type Result<T> = std::result::Result<T, Fault>;
type Id = (u64, [u8; 16]);

fn tool(variable: &str, root: &Path) -> Result<Command> {
    let path =
        PathBuf::from(std::env::var_os(variable).ok_or("qualification tool path not supplied")?);
    if !path.is_absolute() || !path.is_file() {
        return Err("qualification tool must be an absolute installed executable".into());
    }
    let mut command = Command::new(path);
    command.env_clear().current_dir(root).stdin(Stdio::null());
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        command.env("SystemRoot", system_root);
    }
    Ok(command)
}

fn run_tool(command: &mut Command) -> Result<String> {
    let mut process = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = process.try_wait()? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(15) {
            let _ = process.kill();
            process.wait()?;
            return Err("fixture producer or Git command timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut output = Vec::new();
    if status.success() {
        process
            .stdout
            .take()
            .expect("stdout pipe")
            .take(4096)
            .read_to_end(&mut output)?;
        Ok(String::from_utf8(output)?)
    } else {
        process
            .stderr
            .take()
            .expect("stderr pipe")
            .take(4096)
            .read_to_end(&mut output)?;
        Err(format!(
            "fixture command failed ({status}): {}",
            String::from_utf8_lossy(&output)
        )
        .into())
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct FileStamp {
    id: Id,
    size: u64,
    digest: String,
}

fn stamp(file: &File) -> Result<FileStamp> {
    let standard = information!(file, FileStandardInfo, FILE_STANDARD_INFO);
    if standard.Directory || standard.NumberOfLinks != 1 || standard.DeletePending {
        return Err("unexpected bytecode kind, link count or delete state".into());
    }
    let mut streams = [0u64; 512];
    // SAFETY: aligned fixed-size output buffer with lifetime beyond the native call.
    native(unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            streams.as_mut_ptr().cast(),
            size_of_val(&streams) as u32,
        )
    })?;
    let streams = streams.as_ptr().cast::<FILE_STREAM_INFO>();
    let expected: Vec<u16> = "::$DATA".encode_utf16().collect();
    // SAFETY: the fixed header and short default name fit in the output buffer.
    let only_default = unsafe {
        (*streams).NextEntryOffset == 0
            && (*streams).StreamNameLength as usize == size_of_val(expected.as_slice())
            && std::slice::from_raw_parts(
                (&raw const (*streams).StreamName).cast::<u16>(),
                expected.len(),
            ) == expected
    };
    if !only_default {
        return Err("unexpected NTFS data stream".into());
    }
    let size = file.metadata()?.len();
    if size > MAX_BYTES {
        return Err("fixture evidence exceeds the bounded read".into());
    }
    let mut reader = file;
    reader.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::with_capacity(size as usize);
    reader.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != size {
        return Err("file length changed during evidence read".into());
    }
    Ok(FileStamp {
        id: identity(file)?,
        size,
        digest: format!("{:x}", Sha256::digest(bytes)),
    })
}

fn byte_equal(file: &File, expected: &[u8]) -> Result<bool> {
    let mut reader = file;
    reader.seek(SeekFrom::Start(0))?;
    let mut observed = Vec::new();
    reader
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut observed)?;
    Ok(observed == expected)
}

fn missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

struct Ancestors(Vec<File>);

impl Ancestors {
    fn open(path: &Path) -> Result<Self> {
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return Err("fixture has no fixed drive".into());
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || parts.next() != Some(Component::RootDir)
        {
            return Err("unsupported fixture namespace".into());
        }
        let mut current = PathBuf::from(prefix.as_os_str());
        current.push(Path::new(r"\"));
        let drive = relative::parent(&current)?;
        if filesystem(&drive)? != "NTFS" {
            return Err("fixture requires NTFS".into());
        }
        let volume = identity(&drive)?.0;
        let mut pins = vec![drive];
        for component in parts {
            let Component::Normal(leaf) = component else {
                return Err("non-normal ancestor".into());
            };
            current.push(leaf);
            let handle = relative::parent(&current)?;
            if identity(&handle)?.0 != volume {
                return Err("ancestor crossed a volume".into());
            }
            pins.push(handle);
        }
        Ok(Self(pins))
    }

    fn leaf(&self) -> &File {
        self.0.last().expect("drive root retained")
    }
}

fn directory(path: &Path) -> Result<Ancestors> {
    let pins = Ancestors::open(path)?;
    if information!(pins.leaf(), FileCaseSensitiveInfo, FILE_CASE_SENSITIVE_INFO).Flags != 0 {
        return Err("case-sensitive fixture slots are outside the contract".into());
    }
    Ok(pins)
}

struct Fixture {
    _owner: tempfile::TempDir,
    root: PathBuf,
    epoch: Mutex<Epoch>,
    cancelled: AtomicBool,
    registration: Registration,
    journal_id: Id,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Registration {
    root: Id,
    project: Id,
    source_parent: Id,
    vault: Id,
    source: FileStamp,
    artifact: FileStamp,
    allocation_at_registration: u64,
}

impl Fixture {
    fn create() -> Result<Self> {
        let owner = match std::env::var_os("STACKRINSE_STAGE10_TEST_PARENT")
            .or_else(|| std::env::var_os("STACKRINSE_VHD_FIXTURE_ROOT"))
        {
            Some(volume) => tempfile::tempdir_in(volume)?,
            None => tempfile::tempdir()?,
        };
        let root = owner.path().canonicalize()?;
        let project = root.join(PROJECT);
        let cache = project.join(CACHE);
        let vault = root.join(VAULT);
        fs::create_dir(&project)?;
        fs::create_dir(&cache)?;
        fs::create_dir(&vault)?;
        fs::write(
            project.join("pyproject.toml"),
            b"[project]\nname = \"stackrinse-fixture\"\nversion = \"0.0.0\"\n",
        )?;
        let source = project.join(SOURCE);
        let artifact = cache.join(BYTECODE);
        let witness = root.join("comparison.pyc");
        fs::write(&source, SOURCE_BYTES)?;
        let producer_input = open(&source, false, READ_ACCESS)?;
        if !byte_equal(&producer_input, SOURCE_BYTES)? {
            return Err("producer input does not match the fixture".into());
        }
        let version = run_tool(
            tool("STACKRINSE_STAGE10_PYTHON", &root)?
                .args(["-I", "-S", "-B", "-c", include_str!("generated_fixture.py")])
                .arg(&source)
                .arg(&artifact)
                .arg(&witness),
        )?;
        let produced = open(&artifact, false, READ_ACCESS)?;
        let witness = open(&witness, false, READ_ACCESS)?;
        let mut regenerated = Vec::new();
        (&witness)
            .take(MAX_BYTES + 1)
            .read_to_end(&mut regenerated)?;
        if regenerated.len() as u64 > MAX_BYTES
            || regenerated.get(4..8) != Some(&[3, 0, 0, 0])
            || !byte_equal(&produced, &regenerated)?
        {
            return Err("bytecode does not match the producer witness".into());
        }
        let artifact_stamp = stamp(&produced)?;
        let allocation_at_registration = u64::try_from(
            information!(produced, FileStandardInfo, FILE_STANDARD_INFO).AllocationSize,
        )?;
        eprintln!(
            "Producer {} emitted {BYTECODE}, {} logical bytes, {allocation_at_registration} allocated bytes, SHA-256 {}",
            version.trim(),
            artifact_stamp.size,
            artifact_stamp.digest
        );

        let identify = |path: &Path| -> Result<Id> { Ok(identity(directory(path)?.leaf())?) };
        let registration = Registration {
            root: identify(&root)?,
            project: identify(&project)?,
            source_parent: identify(&cache)?,
            vault: identify(&vault)?,
            source: stamp(&producer_input)?,
            artifact: artifact_stamp,
            allocation_at_registration,
        };
        let journal_id = identity(
            &OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(root.join(JOURNAL))?,
        )?;
        let result = Self {
            _owner: owner,
            root,
            epoch: Mutex::new(Epoch { scan: 1, policy: 1 }),
            cancelled: AtomicBool::new(false),
            registration,
            journal_id,
        };
        result.initialize()?;
        Ok(result)
    }

    fn original(&self) -> PathBuf {
        self.root.join(PROJECT).join(CACHE).join(BYTECODE)
    }

    fn quarantined(&self) -> PathBuf {
        self.root.join(VAULT).join(BYTECODE)
    }

    fn db_path(&self) -> PathBuf {
        self.root.join(JOURNAL)
    }

    fn lease(&self) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.root.join("fixture-operation.lock"))
    }

    fn initialize(&self) -> Result<()> {
        let db = open_fixture_journal(&self.db_path(), self.journal_id)?;
        db.execute_batch(JOURNAL_SCHEMA)?;
        db.execute_batch("CREATE TABLE fixture_registration (id INTEGER PRIMARY KEY CHECK(id=1), evidence TEXT NOT NULL);")?;
        db.execute(
            "INSERT INTO fixture_registration VALUES (1, ?)",
            [serde_json::to_string(&self.registration)?],
        )?;
        Ok(())
    }

    fn journal(&self) -> Result<Journal> {
        read_registration(
            open_fixture_journal(&self.db_path(), self.journal_id)?,
            &self.registration,
        )
    }

    fn vault_selection(&self, path: &Path) -> Result<bool> {
        path.strip_prefix(&self.root)?;
        let pins = Ancestors::open(path)?;
        for directory in &pins.0 {
            if identity(directory)? == self.registration.vault {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn review(&self, direction: Direction, options: &ScanOptions) -> Result<Review<Plan>> {
        self.prepare(direction, options, Instant::now())
    }

    fn journal_format(db: &Connection) -> Result<()> {
        let application: i64 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
        let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let integrity: String = db.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        if application != JOURNAL_APPLICATION_ID
            || version != JOURNAL_VERSION
            || integrity != "ok"
            || db.prepare("PRAGMA foreign_key_check")?.exists([])?
        {
            return Err("journal format or integrity check failed".into());
        }
        Ok(())
    }

    fn prepare(
        &self,
        direction: Direction,
        options: &ScanOptions,
        now: Instant,
    ) -> Result<Review<Plan>> {
        let epoch = {
            let mut current = self.epoch.lock().unwrap();
            if direction == Direction::Move {
                current.scan = current
                    .scan
                    .checked_add(1)
                    .ok_or("fixture scan epoch exhausted")?;
            }
            *current
        };
        let project = self.root.join(PROJECT);
        if direction == Direction::Move {
            let report = stackrinse_core::scan(
                std::slice::from_ref(&project),
                options,
                &self.cancelled,
                |_| {},
            )?;
            let expected_cache = project.join(CACHE);
            let candidate = report
                .projects
                .iter()
                .filter(|owner| owner.path == project && !owner.protected)
                .flat_map(|p| &p.candidates)
                .find(|c| {
                    c.path == expected_cache
                        && c.classification == Classification::Rebuildable
                        && c.logical_bytes == self.registration.artifact.size
                });
            if !report.inventory_complete() || candidate.is_none() {
                return Err("current complete, eligible fixture inventory required".into());
            }
        } else if !options.exclusions.is_empty() || !options.protected_projects.is_empty() {
            return Err("restore requires an unchanged private fixture policy".into());
        }
        if *self.epoch.lock().unwrap() != epoch || self.cancelled.load(Ordering::Acquire) {
            return Err("fixture review changed during discovery".into());
        }
        Ok(Review::new(
            Plan {
                direction,
                issued: now,
                registration: self.registration.clone(),
            },
            epoch,
            now,
        ))
    }

    fn live(&self, direction: Direction) -> Result<Live> {
        let project = self.root.join(PROJECT);
        let cache = project.join(CACHE);
        let root = directory(&self.root)?;
        let project_pins = directory(&project)?;
        let from = directory(&cache)?;
        let vault = directory(&self.root.join(VAULT))?;
        let registration = &self.registration;
        if identity(root.leaf())? != registration.root
            || identity(project_pins.leaf())? != registration.project
            || identity(from.leaf())? != registration.source_parent
            || identity(vault.leaf())? != registration.vault
        {
            return Err("registered root, project or slot parent changed".into());
        }
        self.verify_layout()?;
        let source = open(&project.join(SOURCE), false, READ_ACCESS)?;
        if stamp(&source)? != registration.source || !byte_equal(&source, SOURCE_BYTES)? {
            return Err("the producer input changed".into());
        }
        let (input, output) = self.paths(direction);
        let artifact = open(&input, false, WRITE_ACCESS)?;
        if stamp(&artifact)? != registration.artifact {
            return Err("bytecode identity or content changed".into());
        }
        if !missing(&output)? {
            return Err("destination already exists".into());
        }
        Ok(Live {
            _root: root,
            _project: project_pins,
            original: from,
            vault,
            source,
            artifact,
        })
    }

    fn verify_layout(&self) -> Result<()> {
        let project = self.root.join(PROJECT);
        let cache = project.join(CACHE);
        // A real project cannot rely on checks for mutable markers. This contract
        // excludes Git entirely and additionally relies on exclusive fixture ownership.
        for path in [&self.root, &project, &cache] {
            for marker in [".git", ".hg", ".svn"] {
                if !missing(&path.join(marker))? {
                    return Err("repository metadata is outside the fixture contract".into());
                }
            }
        }
        for entry in fs::read_dir(cache)? {
            if entry?.file_name() != BYTECODE {
                return Err("unexpected cache entry".into());
            }
        }
        Ok(())
    }

    fn paths(&self, direction: Direction) -> (PathBuf, PathBuf) {
        match direction {
            Direction::Move => (self.original(), self.quarantined()),
            Direction::Restore => (self.quarantined(), self.original()),
        }
    }

    fn observations(&self) -> [Slot; 2] {
        [self.original(), self.quarantined()]
            .map(|path| observe_slot(&path, &self.registration.artifact))
    }

    fn execute(
        &self,
        approval: Approved<Plan>,
        after_intent: impl FnOnce(),
        after_move: impl FnOnce(),
    ) -> Result<Vec<Progress>> {
        self.execute_with_progress(approval, after_intent, after_move, |_| {})
    }

    fn execute_with_progress(
        &self,
        approval: Approved<Plan>,
        after_intent: impl FnOnce(),
        after_move: impl FnOnce(),
        mut observer: impl FnMut(&Progress),
    ) -> Result<Vec<Progress>> {
        let root_pin = directory(&self.root)?;
        if identity(root_pin.leaf())? != self.registration.root {
            return Err("registered fixture root changed".into());
        }
        let _lease = self.lease()?;
        let epoch = *self.epoch.lock().unwrap();
        let approval = approval.authorize(
            epoch,
            self.cancelled.load(Ordering::Acquire),
            Instant::now(),
            TTL,
        )?;
        let plan = approval.data();
        if plan.registration != self.registration {
            return Err("plan is outside this fixture session".into());
        }
        let mut db = self.journal()?;
        let direction = plan.direction;
        let previous = latest(&db)?;
        match direction {
            Direction::Move if previous.is_none() => self.record_authorization(&mut db, epoch)?,
            Direction::Restore if previous.is_some_and(State::recorded_in_vault) => {}
            _ => return Err("operation is already present or not restorable".into()),
        }
        let mut events = Vec::with_capacity(3);
        let mut report = |state| {
            let progress = Progress::new(self, direction, plan.issued, state);
            observer(&progress);
            events.push(progress);
        };
        report(previous.unwrap_or(State::Authorized));
        let live = match self.live(direction) {
            Ok(live) => live,
            Err(reason) => {
                let refused = if direction == Direction::Move {
                    State::Refused
                } else {
                    State::RestoreRefused
                };
                record(&mut db, refused, &reason.to_string())?;
                report(refused);
                return Ok(events);
            }
        };
        let intent = if direction == Direction::Move {
            State::MoveIntent
        } else {
            State::RestoreIntent
        };
        record(&mut db, intent, "durable intent recorded")?;
        report(intent);
        after_intent();
        // Hold the policy writer gate across the rename. Cancellation is a
        // boundary between items, not a promise to interrupt an in-flight syscall.
        let current = self.epoch.lock().unwrap();
        let validate = || -> Result<()> {
            self.verify_layout()?;
            if stamp(&live.source)? != plan.registration.source
                || stamp(&live.artifact)? != plan.registration.artifact
            {
                return Err("held evidence changed before movement".into());
            }
            approval.check(
                *current,
                self.cancelled.load(Ordering::Acquire),
                Instant::now(),
            )?;
            Ok(())
        };
        if let Err(reason) = validate() {
            drop(current);
            let state = if direction == Direction::Move {
                State::Interrupted
            } else {
                State::RestoreInterrupted
            };
            record(&mut db, state, &reason.to_string())?;
            report(state);
            return Ok(events);
        }
        let target = if direction == Direction::Move {
            live.vault.leaf()
        } else {
            live.original.leaf()
        };
        let result = relative::rename_fixture_leaf(&live.artifact, target, BYTECODE);
        drop(current);
        after_move();
        let [original, vault] = self.observations();
        let decision =
            operation_outcome(intent, result.is_ok(), original, vault).expect("intent decision");
        let reason = result
            .err()
            .map(|error| format!("Native refusal ({:?})", error.raw_os_error()));
        record(
            &mut db,
            decision,
            reason
                .as_deref()
                .unwrap_or("verified both slots by file identity and SHA-256"),
        )?;
        report(decision);
        Ok(events)
    }

    fn record_authorization(&self, db: &mut Connection, epoch: Epoch) -> Result<()> {
        let original = self.original();
        let quarantined = self.quarantined();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let registered = &self.registration;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_millis()
            .to_string();
        tx.execute(
            "INSERT INTO item VALUES (?, 'fixture-plan', 'current-manual-scan', 1, ?, ?, ?, 30000, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![OPERATION, i64::try_from(epoch.scan)?, stackrinse_core::DISCOVERY_RULE_VERSION, now, original.to_str(), quarantined.to_str(),
                format!("{:?}", registered.source_parent), format!("{:?}", registered.vault), format!("{:?}", registered.artifact.id),
                i64::try_from(registered.artifact.size)?, EVIDENCE, format!("SHA-256 {}", registered.artifact.digest)],
        )?;
        append(
            &tx,
            State::Authorized,
            "single-use current inventory approval",
        )?;
        tx.commit()?;
        Ok(())
    }
}

struct Live {
    _root: Ancestors,
    _project: Ancestors,
    original: Ancestors,
    vault: Ancestors,
    source: File,
    artifact: File,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Move,
    Restore,
}

struct Plan {
    direction: Direction,
    issued: Instant,
    registration: Registration,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    artifact: PathBuf,
    direction: Direction,
    journal_state: State,
    elapsed_ms: u128,
    completed: usize,
    refused: usize,
    failed: usize,
    remaining: usize,
    logical_bytes_moved: u64,
    allocation_bytes_at_registration: u64,
    cancellation_requested: bool,
}

impl Progress {
    fn new(fixture: &Fixture, direction: Direction, started: Instant, state: State) -> Self {
        let completed = usize::from(
            matches!(state, State::Quarantined | State::Restored)
                && (direction == Direction::Move || state == State::Restored),
        );
        Self {
            artifact: fixture.paths(direction).0,
            direction,
            journal_state: state,
            elapsed_ms: started.elapsed().as_millis(),
            completed,
            refused: usize::from(matches!(state, State::Refused | State::RestoreRefused)),
            failed: usize::from(matches!(state, State::Failed | State::RestoreFailed)),
            remaining: usize::from(
                state.pending() || direction == Direction::Restore && state == State::Quarantined,
            ),
            logical_bytes_moved: if completed == 1 {
                fixture.registration.artifact.size
            } else {
                0
            },
            allocation_bytes_at_registration: fixture.registration.allocation_at_registration,
            cancellation_requested: fixture.cancelled.load(Ordering::Acquire),
        }
    }
}

fn latest(db: &Connection) -> Result<Option<State>> {
    let mut statement = db.prepare("SELECT state FROM event WHERE op=? ORDER BY seq LIMIT 33")?;
    let mut rows = statement.query([OPERATION])?;
    let mut state = None;
    let mut count = 0;
    while let Some(row) = rows.next()? {
        let next: State = row.get::<_, String>(0)?.parse()?;
        count += 1;
        if count > 32 || !next.can_follow(state) {
            return Err("invalid or overlong fixture journal transition sequence".into());
        }
        state = Some(next);
    }
    Ok(state)
}

fn append(tx: &Transaction<'_>, state: State, detail: &str) -> Result<()> {
    if !state.can_follow(latest(tx)?) {
        return Err("invalid fixture journal transition".into());
    }
    tx.execute(
        "INSERT INTO event(op,state,detail) VALUES (?, ?, ?)",
        params![OPERATION, state.to_string(), detail],
    )?;
    Ok(())
}

fn record(db: &mut Connection, state: State, detail: &str) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    append(&tx, state, detail)?;
    tx.commit()?;
    Ok(())
}

fn observe_slot(path: &Path, expected: &FileStamp) -> Slot {
    if matches!(missing(path), Ok(true)) {
        return Slot::Missing;
    }
    let live = open_with_share(
        path,
        false,
        READ_ACCESS,
        FILE_SHARE_READ | FILE_SHARE_DELETE,
    )
    .ok()
    .and_then(|file| stamp(&file).ok());
    if live.as_ref() == Some(expected) {
        Slot::Matching
    } else {
        Slot::Uncertain
    }
}

struct Journal {
    database: Connection,
    _pinned_leaf: File,
}

impl Deref for Journal {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.database
    }
}

impl DerefMut for Journal {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.database
    }
}

fn open_fixture_journal(path: &Path, expected: Id) -> Result<Journal> {
    // SQLite's Windows VFS does not enforce NOFOLLOW. A separately validated
    // non-delete-shared handle keeps its regular single-link leaf in place.
    let pinned = open_with_share(
        path,
        false,
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )?;
    if identity(&pinned)? != expected {
        return Err("journal identity changed".into());
    }
    let database = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    database.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL; PRAGMA trusted_schema=OFF;",
    )?;
    Ok(Journal {
        database,
        _pinned_leaf: pinned,
    })
}

fn read_registration(db: Journal, expected: &Registration) -> Result<Journal> {
    Fixture::journal_format(&db)?;
    let saved: String = db.query_row(
        "SELECT evidence FROM fixture_registration WHERE id=1",
        [],
        |row| row.get(0),
    )?;
    if serde_json::from_str::<Registration>(&saved)? != *expected {
        return Err("journal registration differs from the session registration".into());
    }
    Ok(db)
}

#[path = "generated_cases.rs"]
mod cases;
