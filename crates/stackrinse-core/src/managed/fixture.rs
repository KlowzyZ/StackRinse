// Shared by the disposable Windows tests and the internal managed qualification build.
use super::*;
use rusqlite::{params, Connection, OpenFlags, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use stackrinse_core::{
    recovery::{
        operation_outcome, Approved, Epoch, Review, Slot, State, JOURNAL_APPLICATION_ID,
        JOURNAL_SCHEMA, JOURNAL_VERSION,
    },
    Classification, ScanOptions,
};
use std::{
    io::{Read, Seek, SeekFrom},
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
const OPERATION: &str = "cpython-bytecode";
const JOURNAL: &str = "recovery-operations.sqlite3";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(30);
const WRITE_ACCESS: u32 = FILE_READ_DATA | FILE_READ_ATTRIBUTES | DELETE | SYNCHRONIZE;
const READ_ACCESS: u32 = FILE_READ_DATA | FILE_READ_ATTRIBUTES;
const EVIDENCE: &str =
    "CPython 3.12 py_compile, checked hash, optimization 0, byte-for-byte regeneration";
type Fault = Box<dyn std::error::Error>;
type Result<T> = std::result::Result<T, Fault>;
pub(super) type Id = (u64, [u8; 16]);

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
pub(super) struct FileStamp {
    pub(super) id: Id,
    pub(super) size: u64,
    pub(super) digest: String,
}

pub(super) fn stamp(file: &File) -> Result<FileStamp> {
    let standard = information!(file, FileStandardInfo, FILE_STANDARD_INFO);
    let tag = information!(file, FileAttributeTagInfo, FILE_ATTRIBUTE_TAG_INFO);
    if standard.Directory
        || standard.NumberOfLinks != 1
        || standard.DeletePending
        || tag.FileAttributes
            & (FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_ENCRYPTED)
            != 0
    {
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

pub(super) fn missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

pub(super) struct Ancestors(Vec<File>);

impl Ancestors {
    pub(super) fn open(path: &Path) -> Result<Self> {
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

    pub(super) fn leaf(&self) -> &File {
        self.0.last().expect("drive root retained")
    }
}

pub(super) fn directory(path: &Path) -> Result<Ancestors> {
    let pins = Ancestors::open(path)?;
    if information!(pins.leaf(), FileCaseSensitiveInfo, FILE_CASE_SENSITIVE_INFO).Flags != 0 {
        return Err("case-sensitive fixture slots are outside the contract".into());
    }
    Ok(pins)
}

pub(super) struct Fixture {
    _owner: Option<tempfile::TempDir>,
    pub(super) root: PathBuf,
    vault_path: PathBuf,
    project: PathBuf,
    epoch: Mutex<Epoch>,
    pub(super) cancelled: AtomicBool,
    pub(super) registration: Registration,
    pub(super) journal_id: Id,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Registration {
    root: Id,
    project: Id,
    source_parent: Id,
    pub(super) vault: Id,
    pub(super) source: FileStamp,
    pub(super) artifact: FileStamp,
    pub(super) allocation_at_registration: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) module: Option<String>,
}

impl Fixture {
    pub(super) fn provision(
        root: PathBuf,
        vault: PathBuf,
        owner: Option<tempfile::TempDir>,
        source_bytes: &[u8],
    ) -> Result<Self> {
        let project = root.join(PROJECT);
        let cache = project.join(CACHE);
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
        fs::write(&source, source_bytes)?;
        let producer_input = open(&source, false, READ_ACCESS)?;
        if !byte_equal(&producer_input, source_bytes)? {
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
            module: None,
        };
        Self::register(root, vault, project, registration, owner)
    }

    #[cfg(feature = "managed-qualification")]
    pub(super) fn enroll_project(
        root: PathBuf,
        vault: PathBuf,
        project: PathBuf,
        options: &ScanOptions,
    ) -> Result<Self> {
        let _root = directory(&root)?;
        // Validate the original spelling before canonicalizing it.
        let project_pin = directory(&project)?;
        let project = project.canonicalize()?;
        let cache = project.join(CACHE);
        let cache_pin = directory(&cache)?;
        verify_layout(&project, &cache, None, true)?;
        let mut entries = fs::read_dir(&cache)?;
        let entry = entries.next().ok_or("The bytecode cache is empty.")??;
        if entries.next().transpose()?.is_some() {
            return Err(
                "A mixed or multi-item bytecode cache is outside the first contract.".into(),
            );
        }
        let leaf = entry.file_name();
        let leaf = leaf
            .to_str()
            .ok_or("The bytecode name is not representable.")?;
        let module = relative::bytecode_module(leaf)
            .ok_or("Only a plain CPython 3.12 cache leaf is supported.")?;
        let source_path = project.join(format!("{module}.py"));
        let source = open(&source_path, false, READ_ACCESS)?;
        let artifact = open(&cache.join(leaf), false, READ_ACCESS)?;
        let source_stamp = stamp(&source)?;
        let artifact_stamp = stamp(&artifact)?;
        let cancel = AtomicBool::new(false);
        eligible_inventory(&project, &cache, artifact_stamp.size, options, &cancel)?;

        // Compile a snapshot in private scratch, never import or run project code.
        let scratch = tempfile::tempdir_in(&root)?;
        let snapshot = scratch.path().join("source.py");
        let witness_path = scratch.path().join("witness.pyc");
        let mut reader = &source;
        reader.seek(SeekFrom::Start(0))?;
        let mut copy = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&snapshot)?;
        if io::copy(&mut reader.take(MAX_BYTES + 1), &mut copy)? != source_stamp.size {
            return Err(
                "The held project source changed while taking the witness snapshot.".into(),
            );
        }
        drop(copy);
        let filename = source_path
            .to_str()
            .ok_or("The source path is not representable.")?;
        let filename = filename.strip_prefix(r"\\?\").unwrap_or(filename);
        run_tool(
            tool("STACKRINSE_STAGE10_PYTHON", scratch.path())?
                .args(["-I", "-S", "-B", "-c", include_str!("project_witness.py")])
                .arg(&snapshot)
                .arg(&witness_path)
                .arg(filename),
        )?;
        let witness = open(&witness_path, false, READ_ACCESS)?;
        let mut bytes = Vec::new();
        (&witness).take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES
            || bytes.get(4..8) != Some(&[3, 0, 0, 0])
            || !byte_equal(&artifact, &bytes)?
            || stamp(&source)? != source_stamp
            || stamp(&artifact)? != artifact_stamp
        {
            return Err("Existing bytecode does not reproduce exactly as checked-hash CPython 3.12.10 output.".into());
        }
        verify_layout(&project, &cache, Some(leaf), true)?;
        fs::create_dir(&vault)?;
        let vault_pin = directory(&vault)?;
        let registration = Registration {
            root: identity(_root.leaf())?,
            project: identity(project_pin.leaf())?,
            source_parent: identity(cache_pin.leaf())?,
            vault: identity(vault_pin.leaf())?,
            source: source_stamp,
            artifact: artifact_stamp,
            allocation_at_registration: information!(
                artifact,
                FileStandardInfo,
                FILE_STANDARD_INFO
            )
            .AllocationSize
            .try_into()?,
            module: Some(module.into()),
        };
        if registration.root.0 != registration.project.0
            || registration.root.0 != registration.vault.0
        {
            return Err("The project and vault must be on the same NTFS volume.".into());
        }
        Self::register(root, vault, project, registration, None)
    }

    fn register(
        root: PathBuf,
        vault: PathBuf,
        project: PathBuf,
        registration: Registration,
        owner: Option<tempfile::TempDir>,
    ) -> Result<Self> {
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
            vault_path: vault,
            project,
            epoch: Mutex::new(Epoch { scan: 1, policy: 1 }),
            cancelled: AtomicBool::new(false),
            registration,
            journal_id,
        };
        result.initialize()?;
        Ok(result)
    }

    #[cfg(feature = "managed-qualification")]
    pub(super) fn reopen(
        root: PathBuf,
        vault_path: PathBuf,
        project: PathBuf,
        registration: Registration,
        journal_id: Id,
    ) -> Result<Self> {
        if registration.module.as_ref().is_some_and(|module| {
            relative::bytecode_module(&format!("{module}.cpython-312.pyc")) != Some(module.as_str())
        }) {
            return Err("Invalid enrolled source module.".into());
        }
        let result = Self {
            _owner: None,
            root,
            vault_path,
            project,
            epoch: Mutex::new(Epoch { scan: 1, policy: 1 }),
            cancelled: AtomicBool::new(false),
            registration,
            journal_id,
        };
        result.verify_ancestry()?;
        result.journal()?;
        Ok(result)
    }

    #[cfg(feature = "managed-qualification")]
    pub(super) fn verify_ancestry(&self) -> Result<()> {
        self.pin_ancestry().map(|_| ())
    }

    #[cfg(feature = "managed-qualification")]
    pub(super) fn pin_ancestry(&self) -> Result<Vec<Ancestors>> {
        let project = &self.project;
        let mut held = Vec::with_capacity(4);
        for (path, expected) in [
            (self.root.clone(), self.registration.root),
            (project.to_owned(), self.registration.project),
            (project.join(CACHE), self.registration.source_parent),
            (self.vault_path.clone(), self.registration.vault),
        ] {
            let pin = directory(&path)?;
            if identity(pin.leaf())? != expected {
                return Err("registered directory was replaced or relocated".into());
            }
            held.push(pin);
        }
        Ok(held)
    }

    pub(super) fn original(&self) -> PathBuf {
        self.project.join(CACHE).join(self.artifact_leaf())
    }

    pub(super) fn quarantined(&self) -> PathBuf {
        self.vault_path.join(self.vault_leaf())
    }

    #[cfg(feature = "managed-qualification")]
    pub(super) fn project_dir(&self) -> &Path {
        &self.project
    }

    fn artifact_leaf(&self) -> String {
        self.registration.module.as_ref().map_or_else(
            || BYTECODE.to_owned(),
            |module| format!("{module}.cpython-312.pyc"),
        )
    }

    fn vault_leaf(&self) -> &str {
        if self.registration.module.is_some() {
            "artifact.stackrinse-held"
        } else {
            BYTECODE
        }
    }

    pub(super) fn source_leaf(&self) -> String {
        self.registration
            .module
            .as_ref()
            .map_or_else(|| SOURCE.to_owned(), |module| format!("{module}.py"))
    }

    pub(super) fn db_path(&self) -> PathBuf {
        self.root.join(JOURNAL)
    }

    pub(super) fn lease(&self) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.root.join("fixture-operation.lock"))
    }

    pub(super) fn initialize(&self) -> Result<()> {
        let db = open_fixture_journal(&self.db_path(), self.journal_id)?;
        db.execute_batch(JOURNAL_SCHEMA)?;
        db.execute_batch("CREATE TABLE fixture_registration (id INTEGER PRIMARY KEY CHECK(id=1), evidence TEXT NOT NULL);")?;
        db.execute(
            "INSERT INTO fixture_registration VALUES (1, ?)",
            [serde_json::to_string(&self.registration)?],
        )?;
        Ok(())
    }

    pub(super) fn journal(&self) -> Result<Journal> {
        read_registration(
            open_fixture_journal(&self.db_path(), self.journal_id)?,
            &self.registration,
        )
    }

    pub(super) fn review(
        &self,
        direction: Direction,
        options: &ScanOptions,
    ) -> Result<Review<Plan>> {
        self.prepare(direction, options, Instant::now())
    }

    pub(super) fn journal_format(db: &Connection) -> Result<()> {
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
        let project = &self.project;
        if direction == Direction::Move {
            eligible_inventory(
                project,
                &project.join(CACHE),
                self.registration.artifact.size,
                options,
                &self.cancelled,
            )?;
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
        self.locked_pair(direction, FILE_SHARE_READ)
    }

    pub(super) fn locked_pair(&self, direction: Direction, sharing: u32) -> Result<Live> {
        let project = &self.project;
        let cache = project.join(CACHE);
        let root = directory(&self.root)?;
        let project_pins = directory(project)?;
        let from = directory(&cache)?;
        let vault = directory(&self.vault_path)?;
        let registration = &self.registration;
        if identity(root.leaf())? != registration.root
            || identity(project_pins.leaf())? != registration.project
            || identity(from.leaf())? != registration.source_parent
            || identity(vault.leaf())? != registration.vault
        {
            return Err("registered root, project or slot parent changed".into());
        }
        self.verify_layout()?;
        let source = open(&project.join(self.source_leaf()), false, READ_ACCESS)?;
        if stamp(&source)? != registration.source {
            return Err("the producer input changed".into());
        }
        let (input, output) = self.paths(direction);
        let artifact = open_with_share(&input, false, WRITE_ACCESS, sharing)?;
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

    pub(super) fn verify_layout(&self) -> Result<()> {
        if self.registration.module.is_none() {
            verify_markers(&self.root)?;
        }
        verify_layout(
            &self.project,
            &self.project.join(CACHE),
            Some(&self.artifact_leaf()),
            self.registration.module.is_some(),
        )
    }

    pub(super) fn paths(&self, direction: Direction) -> (PathBuf, PathBuf) {
        match direction {
            Direction::Move => (self.original(), self.quarantined()),
            Direction::Restore => (self.quarantined(), self.original()),
        }
    }

    pub(super) fn observations(&self) -> [Slot; 2] {
        [self.original(), self.quarantined()]
            .map(|path| observe_slot(&path, &self.registration.artifact))
    }

    pub(super) fn execute_with_gate(
        &self,
        approval: Approved<Plan>,
        after_intent: impl FnOnce(),
        after_move: impl FnOnce(),
        mut observer: impl FnMut(&Progress),
        authorized_at_dispatch: impl FnOnce() -> bool,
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
                !authorized_at_dispatch() || self.cancelled.load(Ordering::Acquire),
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
        let leaf = match direction {
            Direction::Move => self.vault_leaf().to_owned(),
            Direction::Restore => self.artifact_leaf(),
        };
        let result = relative::rename_fixture_leaf(&live.artifact, target, &leaf);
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

fn eligible_inventory(
    project: &Path,
    cache: &Path,
    bytes: u64,
    options: &ScanOptions,
    cancel: &AtomicBool,
) -> Result<()> {
    let report = stackrinse_core::scan(&[project.to_owned()], options, cancel, |_| {})?;
    let candidate = report
        .projects
        .iter()
        .filter(|owner| owner.path == project && !owner.protected)
        .flat_map(|owner| &owner.candidates)
        .find(|candidate| {
            candidate.path == cache
                && candidate.classification == Classification::Rebuildable
                && candidate.logical_bytes == bytes
        });
    if !report.inventory_complete() || candidate.is_none() {
        return Err("A complete, unprotected scan of the exact bytecode cache is required.".into());
    }
    Ok(())
}

fn verify_markers(path: &Path) -> Result<()> {
    for marker in [".git", ".hg", ".svn"] {
        if !missing(&path.join(marker))? {
            return Err(
                "Repository-managed projects are outside the first cleanup contract.".into(),
            );
        }
    }
    Ok(())
}

fn verify_layout(project: &Path, cache: &Path, leaf: Option<&str>, ordinary: bool) -> Result<()> {
    if ordinary {
        for ancestor in project.ancestors() {
            verify_markers(ancestor)?;
        }
    } else {
        verify_markers(project)?;
    }
    verify_markers(cache)?;
    if let Some(leaf) = leaf {
        for entry in fs::read_dir(cache)? {
            if entry?.file_name() != leaf {
                return Err("The cache contains unexpected entries.".into());
            }
        }
    }
    Ok(())
}

pub(super) struct Live {
    _root: Ancestors,
    _project: Ancestors,
    pub(super) original: Ancestors,
    pub(super) vault: Ancestors,
    pub(super) source: File,
    pub(super) artifact: File,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Direction {
    Move,
    Restore,
}

pub(super) struct Plan {
    direction: Direction,
    issued: Instant,
    registration: Registration,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Progress {
    artifact: PathBuf,
    direction: Direction,
    pub(super) journal_state: State,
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

pub(super) fn latest(db: &Connection) -> Result<Option<State>> {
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

pub(super) fn record(db: &mut Connection, state: State, detail: &str) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    append(&tx, state, detail)?;
    tx.commit()?;
    Ok(())
}

pub(super) fn observe_slot(path: &Path, expected: &FileStamp) -> Slot {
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

pub(super) struct Journal {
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

pub(super) fn open_fixture_journal(path: &Path, expected: Id) -> Result<Journal> {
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
    // These fixture databases use rollback journaling. Unresolved sidecars are
    // preserved for inspection rather than letting SQLite follow a new pathname.
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        if !missing(Path::new(&sidecar))? {
            return Err("Unresolved SQLite sidecar. Preserve the fixture for inspection.".into());
        }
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
