//! Windows-only internal qualification. Public inputs are operations and fixed item ordinals.
mod fixture;
mod native;
#[cfg(feature = "managed-preview")]
mod preview;

use crate::{
    recovery::{reconcile, Approved, Epoch, Review, Slot, State},
    ScanOptions,
};
use fixture::{
    byte_equal, directory, eligible_inventory, latest, missing, record, run_tool, stamp, tool,
    verify_layout, Direction, Fixture, Id, Plan, Registration, CACHE, MAX_BYTES, OPERATION,
    READ_ACCESS,
};
use native as relative;
use native::{filesystem, identity, information, native, open, open_with_share};
use rusqlite::{params, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use windows_sys::Win32::Storage::FileSystem::*;

const AREA: &str = "stackrinse-stage11";
const PRACTICAL_AREA: &str = "stackrinse-stage12";
const SHELL_AREA: &str = "stackrinse-stage13";
const PRACTICAL_PROJECTS: &str = "stage12-projects";
const VAULT: &str = "managed-vault";
const ENROLLMENT: &str = "enrollment.json";
const LEASE: &str = "managed.lock";
const SLOTS: [&str; 2] = ["sample-a", "sample-b"];
const SOURCE_SIZES: [usize; 2] = [1024 * 1024, 4 * 1024 * 1024];
const MAX_ENROLLMENT: u64 = 16 * 1024;
const LEAF_ACCESS: u32 = FILE_READ_DATA | FILE_READ_ATTRIBUTES;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    version: u8,
    volume: String,
    root: Id,
    vault: Id,
    lock: Id,
    members: Vec<(Registration, Id)>,
}

pub struct Area {
    root: PathBuf,
    volume: PathBuf,
    enrollment: Enrollment,
    members: Vec<Fixture>,
    allow_removal: bool,
    registered_vault: bool,
    packaged_fixture: bool,
    vault_path: PathBuf,
    _lease: File,
    _enrollment_pin: File,
    _root_pin: fixture::Ancestors,
    _vault_pin: fixture::Ancestors,
    _scan_marker: Option<File>,
}

/// Native object evidence from the approved folder selection. The desktop can
/// compare logical bytes with its scan but cannot construct this evidence.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct ShellEvidence {
    project: Id,
    cache: Id,
    source: Id,
    artifact: Id,
    pub logical_bytes: u64,
}

impl ShellEvidence {
    fn capture(project: &File, cache: &File, source: &File, artifact: &File) -> Result<Self> {
        Ok(Self {
            project: identity(project)?,
            cache: identity(cache)?,
            source: identity(source)?,
            artifact: identity(artifact)?,
            logical_bytes: artifact.metadata()?.len(),
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Quarantine,
    Restore,
    Remove,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Quarantine => "quarantine",
            Self::Restore => "restore",
            Self::Remove => "remove",
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: usize,
    pub original: PathBuf,
    pub vault: PathBuf,
    pub identity: String,
    pub producer: &'static str,
    pub refusal: Option<String>,
    pub sha256: String,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub state: String,
    pub steps: Vec<(String, String)>,
    pub observations: Vec<Observation>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub action: String,
    pub free_before: i64,
    pub free_after: i64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub action: Action,
    pub id: usize,
    pub state: String,
    pub completed: usize,
    pub refused: usize,
    pub failed: usize,
    pub remaining: usize,
    pub logical_bytes: u64,
    pub elapsed_ms: u64,
    pub measurement_available: Option<bool>,
}

pub struct Selection {
    area: Id,
    action: Action,
    plans: Vec<(usize, Option<Review<Plan>>)>,
    issued: Instant,
}

fn volume_identity(volume: &Path) -> Result<String> {
    let name: Vec<_> = volume.as_os_str().encode_wide().chain([0]).collect();
    let mut guid = [0u16; 64];
    // SAFETY: the drive root is NUL-terminated and the output buffer has the stated capacity.
    native(unsafe {
        GetVolumeNameForVolumeMountPointW(name.as_ptr(), guid.as_mut_ptr(), guid.len() as u32)
    })?;
    let end = guid
        .iter()
        .position(|&unit| unit == 0)
        .ok_or("invalid volume GUID")?;
    Ok(String::from_utf16(&guid[..end])?)
}

fn fixture_volume() -> Result<PathBuf> {
    if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || std::env::var("RUNNER_ENVIRONMENT").as_deref() != Ok("github-hosted")
    {
        return Err("This operation requires the disposable hosted qualification runner.".into());
    }
    let drive = std::env::var("STACKRINSE_VHD_FIXTURE_ROOT")?;
    let bytes = drive.as_bytes();
    if !matches!(bytes, [b'A'..=b'Z', b':', b'\\'])
        || std::env::var("SystemDrive").is_ok_and(|root| drive[..2].eq_ignore_ascii_case(&root))
    {
        return Err("A dedicated qualification drive is required.".into());
    }
    let volume = PathBuf::from(drive);
    let disk = directory(&volume)?;
    let mut label = [0u16; 32];
    // SAFETY: the retained root handle is live and the label buffer is writable.
    native(unsafe {
        GetVolumeInformationByHandleW(
            disk.leaf().as_raw_handle(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    })?;
    let end = label
        .iter()
        .position(|&unit| unit == 0)
        .ok_or("invalid volume label")?;
    if String::from_utf16(&label[..end])? != "StackRinse fixture"
        || filesystem(disk.leaf())? != "NTFS"
    {
        return Err("The verified disposable NTFS volume is required.".into());
    }
    Ok(volume)
}

fn bound_volume(expected: &str) -> Result<PathBuf> {
    let volume = fixture_volume()?;
    if !volume_identity(&volume)?.eq_ignore_ascii_case(expected) {
        return Err(
            "The disposable volume does not match the binary's qualification binding.".into(),
        );
    }
    Ok(volume)
}

fn read_enrollment(root: &Path) -> Result<Enrollment> {
    let file = open(&root.join(ENROLLMENT), false, LEAF_ACCESS)?;
    let mut bytes = Vec::new();
    file.take(MAX_ENROLLMENT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ENROLLMENT {
        return Err("Enrollment evidence is over the size limit.".into());
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn source(sample: usize) -> Vec<u8> {
    let mut source = b"PAYLOAD = \"".to_vec();
    source.resize(source.len() + SOURCE_SIZES[sample], b'A' + sample as u8);
    source.extend_from_slice(b"\"\n");
    source
}

fn provision(
    root: &Path,
    volume: &Path,
    practical: bool,
    slots: &[&str],
    options: &ScanOptions,
    expected: Option<&ShellEvidence>,
    packaged: Option<(&Path, &[u8], &[u8])>,
) -> Result<()> {
    fs::create_dir(root)?;
    let root_pin = directory(root)?;
    let root = root.canonicalize()?;
    let vault = vault_path(&root, practical);
    fs::create_dir(&vault)?;
    if practical {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(vault.join(crate::policy::VAULT_MARKER))?
            .sync_all()?;
    }
    let vault_pin = directory(&vault)?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(LEASE))?;
    let mut members = Vec::with_capacity(slots.len());
    for (id, &slot) in slots.iter().enumerate() {
        let folder = root.join(slot);
        fs::create_dir(&folder)?;
        let fixture = if practical {
            Fixture::enroll_project(
                folder,
                vault.join(slot),
                packaged
                    .map_or_else(
                        || volume.join(PRACTICAL_PROJECTS),
                        |(projects, _, _)| projects.to_owned(),
                    )
                    .join(slot),
                options,
                expected,
                packaged.map(|(_, source, bytecode)| (source, bytecode)),
            )?
        } else {
            Fixture::provision(folder, vault.join(slot), None, &source(id))?
        };
        fixture.journal()?.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE managed_version (version INTEGER NOT NULL CHECK(version=2));
             INSERT INTO managed_version VALUES (2);
             CREATE TABLE observation (seq INTEGER PRIMARY KEY, action TEXT NOT NULL, before_bytes INTEGER NOT NULL, after_bytes INTEGER NOT NULL);
             CREATE TABLE disposition (seq INTEGER PRIMARY KEY, after_event INTEGER NOT NULL, state TEXT NOT NULL, detail TEXT NOT NULL,
               recorded_ms INTEGER NOT NULL DEFAULT (CAST(unixepoch('subsec') * 1000 AS INTEGER)));
             CREATE TABLE quarantine_clock (event INTEGER PRIMARY KEY REFERENCES event(seq), recorded_ms INTEGER NOT NULL CHECK(recorded_ms > 0));
             CREATE TRIGGER remember_quarantine AFTER INSERT ON event WHEN NEW.state='quarantined'
             BEGIN INSERT INTO quarantine_clock VALUES (NEW.seq, CAST(unixepoch('subsec') * 1000 AS INTEGER)); END;
             COMMIT;",
        )?;
        members.push((fixture.registration, fixture.journal_id));
    }
    let enrollment = Enrollment {
        version: 1,
        volume: volume_identity(volume)?,
        root: identity(root_pin.leaf())?,
        vault: identity(vault_pin.leaf())?,
        lock: identity(&lock)?,
        members,
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(ENROLLMENT))?;
    serde_json::to_writer(&mut file, &enrollment)?;
    file.flush()?;
    file.sync_all()?;
    if expected.is_some() || packaged.is_some() {
        // The installed fixture proves the same durable exclusion consumed by
        // the ordinary scanner, automation, Developer Storage and the CLI.
        crate::vaults::register_disposable_vault(vault_pin.leaf())?;
    }
    Ok(())
}

fn vault_path(root: &Path, practical: bool) -> PathBuf {
    root.join(if practical {
        crate::policy::VAULT_DIRECTORY
    } else {
        VAULT
    })
}

fn policy_target(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        return Ok(path.to_owned());
    }
    if path
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Err("Parent-relative cleanup policies are unsupported.".into());
    }
    // A quarantined original is absent. Resolve the nearest existing parent
    // so DOS and verbatim spellings still refer to the same original slot.
    for ancestor in path.ancestors() {
        match fs::symlink_metadata(ancestor) {
            Ok(meta) if !crate::policy::linked(&meta) => {
                let actual = ancestor.canonicalize()?;
                let rest = path.strip_prefix(ancestor)?;
                return if rest.as_os_str().is_empty() {
                    Ok(actual)
                } else {
                    Ok(actual.join(rest))
                };
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            _ => return Err("A cleanup protection path could not be verified.".into()),
        }
    }
    Err("A cleanup protection path has no verified ancestor.".into())
}

fn permit_project(path: &Path, cache: &Path, options: &ScanOptions) -> Result<()> {
    let rules = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|path| policy_target(path))
            .collect::<Result<Vec<_>>>()
    };
    let options = ScanOptions {
        exclusions: rules(&options.exclusions)?,
        protected_projects: rules(&options.protected_projects)?,
    };
    if path
        .ancestors()
        .chain(cache.ancestors())
        .any(|item| crate::policy::excluded(item, &options))
        || options
            .protected_projects
            .iter()
            .any(|p| crate::within(cache, p) || crate::within(p, cache) || crate::within(path, p))
        || options
            .exclusions
            .iter()
            .any(|p| p.is_absolute() && crate::within(p, cache))
    {
        return Err(
            "An unprotected project, source, and cache are required by the cleanup contract."
                .into(),
        );
    }
    Ok(())
}

// Compile a snapshot in private scratch, never import or run project code.
fn compile_witness(
    root: &Path,
    source_path: &Path,
    source: &File,
    source_size: u64,
) -> Result<Vec<u8>> {
    let scratch = tempfile::tempdir_in(root)?;
    let snapshot = scratch.path().join("source.py");
    let witness_path = scratch.path().join("witness.pyc");
    let mut reader = source;
    reader.seek(SeekFrom::Start(0))?;
    let mut copy = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&snapshot)?;
    if io::copy(&mut reader.take(MAX_BYTES + 1), &mut copy)? != source_size {
        return Err("The held project source changed while taking the witness snapshot.".into());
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
    Ok(bytes)
}

impl Fixture {
    pub(super) fn enroll_project(
        root: PathBuf,
        vault: PathBuf,
        project: PathBuf,
        options: &ScanOptions,
        expected: Option<&ShellEvidence>,
        packaged: Option<(&[u8], &[u8])>,
    ) -> Result<Self> {
        let root_pin = directory(&root)?;
        // Validate the original spelling before canonicalizing it.
        let project_pin = directory(&project)?;
        let project = project.canonicalize()?;
        let cache = project.join(CACHE);
        permit_project(&project, &cache, options)?;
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
        permit_project(&source_path, &cache, options)?;
        permit_project(&cache.join(leaf), &cache, options)?;
        let source = open(&source_path, false, READ_ACCESS)?;
        let artifact = open(&cache.join(leaf), false, READ_ACCESS)?;
        if let Some(expected) = expected {
            let current =
                ShellEvidence::capture(project_pin.leaf(), cache_pin.leaf(), &source, &artifact)?;
            if current != *expected {
                return Err("The project or bytecode changed after folder selection. Choose it again and rescan.".into());
            }
        }
        let source_stamp = stamp(&source)?;
        let artifact_stamp = stamp(&artifact)?;
        let cancel = AtomicBool::new(false);
        eligible_inventory(&project, &cache, artifact_stamp.size, options, &cancel)?;

        let bytes = if let Some((expected_source, witness)) = packaged {
            if !byte_equal(&source, expected_source)? {
                return Err(
                    "The example source no longer matches the packaged CPython input.".into(),
                );
            }
            std::borrow::Cow::Borrowed(witness)
        } else {
            std::borrow::Cow::Owned(compile_witness(
                &root,
                &source_path,
                &source,
                source_stamp.size,
            )?)
        };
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
            root: identity(root_pin.leaf())?,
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

    fn permits(&self, options: &ScanOptions) -> Result<()> {
        let cache = self.project_dir().join("__pycache__");
        permit_project(&self.original(), &cache, options)?;
        permit_project(
            &self.project_dir().join(self.source_leaf()),
            &cache,
            options,
        )
    }
}

impl Area {
    /// The qualification driver chooses one of its two compile-time fixture variants.
    pub fn open_bound(expected_volume: &str) -> Result<Self> {
        Self::open_on_bound_volume(expected_volume, false, &ScanOptions::default())
    }

    pub fn open_practical_bound(expected_volume: &str, options: &ScanOptions) -> Result<Self> {
        Self::open_on_bound_volume(expected_volume, true, options)
    }

    fn open_on_bound_volume(
        expected_volume: &str,
        practical: bool,
        options: &ScanOptions,
    ) -> Result<Self> {
        Self::open_area_variant(
            bound_volume(expected_volume)?,
            if practical { PRACTICAL_AREA } else { AREA },
            practical,
            options,
        )
    }

    /// The normal shell qualification can enroll only its one fixed project.
    /// Merely viewing recovery records never creates an enrollment.
    pub fn open_shell_bound(
        expected_volume: &str,
        expected: Option<&ShellEvidence>,
        options: &ScanOptions,
        allow_removal: bool,
    ) -> Result<Option<Self>> {
        let volume = bound_volume(expected_volume)?;
        let root = volume.join(SHELL_AREA);
        if missing(&root)? {
            let Some(expected) = expected else {
                return Ok(None);
            };
            let picked = volume.join(PRACTICAL_PROJECTS).join(SLOTS[0]);
            if Self::shell_evidence(expected_volume, &picked, options)? != *expected {
                return Err("The project or bytecode changed after folder selection. Choose it again and rescan.".into());
            }
            provision(
                &root,
                &volume,
                true,
                &SLOTS[..1],
                options,
                Some(expected),
                None,
            )?;
        }
        Self::reopen_area(
            volume,
            &root,
            true,
            &SLOTS[..1],
            options,
            allow_removal,
            None,
        )
        .map(Some)
    }

    pub fn shell_project(expected_volume: &str) -> Result<PathBuf> {
        let path = bound_volume(expected_volume)?
            .join(PRACTICAL_PROJECTS)
            .join(SLOTS[0]);
        let _pins = directory(&path)?;
        Ok(path.canonicalize()?)
    }

    pub fn shell_evidence(
        expected_volume: &str,
        picked: &Path,
        options: &ScanOptions,
    ) -> Result<ShellEvidence> {
        let allowed = bound_volume(expected_volume)?
            .join(PRACTICAL_PROJECTS)
            .join(SLOTS[0]);
        Self::project_evidence(&allowed, picked, options)
    }

    fn project_evidence(
        allowed: &Path,
        picked: &Path,
        options: &ScanOptions,
    ) -> Result<ShellEvidence> {
        let _allowed = directory(allowed)?;
        let canonical = allowed.canonicalize()?;
        if picked != allowed && picked != canonical {
            return Err("The chosen folder is outside the bound qualification project.".into());
        }
        let project_pin = directory(picked)?;
        let project = picked.canonicalize()?;
        if project != canonical {
            return Err("The chosen folder is outside the bound qualification project.".into());
        }
        let cache = project.join(CACHE);
        permit_project(&project, &cache, options)?;
        let cache_pin = directory(&cache)?;
        verify_layout(&project, &cache, None, true)?;
        let mut entries = fs::read_dir(&cache)?;
        let name = entries
            .next()
            .ok_or("The bytecode cache is empty.")??
            .file_name();
        if entries.next().transpose()?.is_some() {
            return Err("The bytecode cache is mixed.".into());
        }
        let leaf = name.to_str().ok_or("The bytecode name is not supported.")?;
        let module = relative::bytecode_module(leaf)
            .ok_or("Only a plain CPython 3.12 cache leaf is supported.")?;
        let source_path = project.join(format!("{module}.py"));
        let artifact_path = cache.join(leaf);
        permit_project(&source_path, &cache, options)?;
        permit_project(&artifact_path, &cache, options)?;
        let source = open(&source_path, false, READ_ACCESS)?;
        let artifact = open(&artifact_path, false, READ_ACCESS)?;
        ShellEvidence::capture(project_pin.leaf(), cache_pin.leaf(), &source, &artifact)
    }

    pub fn check_shell_evidence(&self, index: usize, expected: &ShellEvidence) -> Result<()> {
        let record = &self
            .members
            .get(index)
            .ok_or("Unknown enrolled item.")?
            .registration;
        let enrolled = ShellEvidence {
            project: record.project,
            cache: record.source_parent,
            source: record.source.id,
            artifact: record.artifact.id,
            logical_bytes: record.artifact.size,
        };
        if enrolled != *expected {
            return Err("The selected native file no longer matches the enrolled file.".into());
        }
        Ok(())
    }

    #[cfg(test)]
    fn open_area(volume: PathBuf, scope: &str) -> Result<Self> {
        Self::open_area_variant(volume, scope, false, &ScanOptions::default())
    }

    fn open_area_variant(
        volume: PathBuf,
        scope: &str,
        practical: bool,
        options: &ScanOptions,
    ) -> Result<Self> {
        let root = volume.join(scope);
        if missing(&root)? && std::env::var("STACKRINSE_STAGE11_INITIALIZE").as_deref() == Ok("1") {
            provision(&root, &volume, practical, &SLOTS, options, None, None)?;
        }
        Self::reopen_area(volume, &root, practical, &SLOTS, options, true, None)
    }

    fn reopen_area(
        volume: PathBuf,
        root: &Path,
        practical: bool,
        slots: &[&str],
        options: &ScanOptions,
        allow_removal: bool,
        projects: Option<&Path>,
    ) -> Result<Self> {
        let root_pin = directory(root)?;
        let root = root.canonicalize()?;
        let enrollment_pin = open(&root.join(ENROLLMENT), false, LEAF_ACCESS)?;
        let enrollment = read_enrollment(&root)?;
        if enrollment.version != 1
            || volume_identity(&volume)? != enrollment.volume
            || identity(root_pin.leaf())? != enrollment.root
            || enrollment.members.len() != slots.len()
        {
            return Err("The persisted enrollment does not match this volume and root.".into());
        }
        let lease = open_with_share(
            &root.join(LEASE),
            false,
            FILE_READ_ATTRIBUTES | FILE_WRITE_DATA,
            0,
        )?;
        if identity(&lease)? != enrollment.lock {
            return Err("The enrollment lease was replaced.".into());
        }
        let vault_path = vault_path(&root, practical);
        let reopen = |slot, (registration, journal_id): (Registration, Id)| {
            if practical != registration.module.is_some() {
                return Err(
                    "The persisted registration belongs to another operation contract.".into(),
                );
            }
            let project = if practical {
                let path = projects
                    .map_or_else(|| volume.join(PRACTICAL_PROJECTS), Path::to_owned)
                    .join(slot);
                directory(&path)?;
                path.canonicalize()?
            } else {
                root.join(slot).join("project")
            };
            Fixture::reopen(
                root.join(slot),
                vault_path.join(slot),
                project,
                registration,
                journal_id,
            )
        };
        let members = slots
            .iter()
            .copied()
            .zip(enrollment.members.iter().cloned())
            .map(|(slot, registration)| reopen(slot, registration))
            .collect::<Result<Vec<_>>>()?;
        let vault_pin = directory(&vault_path)?;
        let marker = practical
            .then(|| {
                open(
                    &vault_path.join(crate::policy::VAULT_MARKER),
                    false,
                    LEAF_ACCESS,
                )
            })
            .transpose()?;
        let result = Self {
            root,
            volume,
            enrollment,
            members,
            allow_removal,
            registered_vault: slots.len() == 1 || projects.is_some(),
            packaged_fixture: projects.is_some(),
            vault_path,
            _lease: lease,
            _enrollment_pin: enrollment_pin,
            _root_pin: root_pin,
            _vault_pin: vault_pin,
            _scan_marker: marker,
        };
        result.recover(options)?;
        Ok(result)
    }

    fn verify(&self) -> Result<()> {
        if read_enrollment(&self.root)? != self.enrollment
            || volume_identity(&self.volume)? != self.enrollment.volume
            || identity(directory(&self.root)?.leaf())? != self.enrollment.root
            || identity(directory(&self.vault_path)?.leaf())? != self.enrollment.vault
        {
            return Err("The registered producer or vault identity changed.".into());
        }
        if self.registered_vault && !crate::vaults::Vaults::registered(self.enrollment.vault)? {
            return Err("The enrolled vault is absent from the durable scanner index.".into());
        }
        for member in &self.members {
            member.verify_ancestry()?;
        }
        Ok(())
    }

    fn recover(&self, options: &ScanOptions) -> Result<()> {
        self.verify()?;
        for member in &self.members {
            let _pins = member.pin_ancestry()?;
            let mut db = member.journal()?;
            self.check_db(&db)?;
            if let Some(state) = latest(&db)?.filter(|state| state.pending()) {
                if member.permits(options).is_err() {
                    continue;
                }
                let [source, vault] = member.observations();
                let result = reconcile(state, source, vault).ok_or("invalid recovery intent")?;
                record(
                    &mut db,
                    result,
                    "Reopened journal and verified surviving slots. No movement replay.",
                )?;
            }
            if disposition(&db)? == Some("remove_intent".into()) {
                append_disposition(
                    &mut db,
                    "remove_ambiguous",
                    "Interrupted removal requires manual inspection. No removal replay.",
                )?;
            }
        }
        Ok(())
    }

    fn check_db(&self, db: &rusqlite::Connection) -> Result<()> {
        match journal_version(db)? {
            1 | 2 => Ok(()),
            _ => Err("Unsupported managed journal version.".into()),
        }
    }

    fn removal_journal_verified(&self, db: &rusqlite::Connection) -> Result<bool> {
        if !self.allow_removal || journal_version(db)? != 2 {
            // Earlier journals remain restorable but lack the custody checkpoint.
            return Ok(false);
        }
        // Verify that the exact operation committed custody. Its timestamp is audit evidence.
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM quarantine_clock WHERE typeof(recorded_ms)='integer' AND recorded_ms > 0 AND event =
               (SELECT seq FROM event WHERE op=? AND state='quarantined' ORDER BY seq DESC LIMIT 1))",
            [OPERATION], |row| row.get(0),
        )?)
    }

    pub fn view(&self) -> Result<Vec<Item>> {
        self.view_with_options(&ScanOptions::default())
    }

    pub fn view_with_options(&self, options: &ScanOptions) -> Result<Vec<Item>> {
        self.verify()?;
        let revoked = !missing(&self.root.join("revoked"))?;
        let unresolved = self.unresolved()?;
        self.members.iter().enumerate().map(|(id, member)| {
            let db = member.journal()?;
            self.check_db(&db)?;
            let current = latest(&db)?;
            let removal = disposition(&db)?;
            let steps = db.prepare(
                "SELECT state, detail FROM (
                    SELECT seq AS checkpoint, 0 AS kind, seq, state, detail FROM event
                    UNION ALL
                    SELECT after_event, 1, seq, state, detail FROM disposition
                ) ORDER BY checkpoint, kind, seq LIMIT 36",
            )?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
            let evidence = &member.registration.artifact;
            let state = if current == Some(State::Restored) {
                State::Restored.to_string()
            } else {
                removal.clone().or_else(|| current.map(|value| value.to_string())).unwrap_or_else(|| "available".into())
            };
            let blocked = if revoked {
                Some("The producer registration is revoked.".into())
            } else {
                member.permits(options).and_then(|_| member.verify_layout()).err().map(|e| e.to_string())
            };
            let actions = if blocked.is_some() {
                Vec::new()
            } else {
                match (current, removal.as_deref(), member.observations()) {
                    (None, None, [Slot::Matching, Slot::Missing]) => vec![Action::Quarantine],
                    (Some(s), None | Some("remove_refused"), [Slot::Missing, Slot::Matching]) if s.recorded_in_vault() => {
                        if unresolved || removal.is_some() || !self.removal_journal_verified(&db)? { vec![Action::Restore] } else { vec![Action::Restore, Action::Remove] }
                    }
                    _ => Vec::new(),
                }
            };
            let observations = db.prepare("SELECT action, before_bytes, after_bytes FROM observation ORDER BY seq LIMIT 33")?
                .query_map([], |r| Ok(Observation { action: r.get(0)?, free_before: r.get(1)?, free_after: r.get(2)? }))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Item { id, original: member.original(), vault: member.quarantined(), state, steps, observations,
                refusal: blocked.or_else(|| (actions.is_empty() && (current.is_none() || current.is_some_and(State::recorded_in_vault)) && removal.is_none())
                    .then(|| "The current file or destination does not match the recorded evidence.".into())),
                producer: if self.packaged_fixture { "Packaged fixture compiled with CPython 3.12.10 in checked-hash mode" }
                    else if member.registration.module.is_some() { "CPython 3.12.10 checked-hash bytecode reproduced from held project source" }
                    else { "App-managed CPython 3.12 checked-hash bytecode" },
                identity: format!("{:?}", evidence.id), sha256: evidence.digest.clone(),
                logical_bytes: evidence.size, allocated_bytes: member.registration.allocation_at_registration, actions })
        }).collect()
    }

    pub fn scan(&self) -> Result<Vec<Item>> {
        self.scan_with_options(&ScanOptions::default())
    }

    pub fn scan_with_options(&self, options: &ScanOptions) -> Result<Vec<Item>> {
        self.verify()?;
        let cancel = AtomicBool::new(false);
        let roots = if self.members[0].registration.module.is_some() {
            self.members
                .iter()
                .map(|item| item.project_dir().to_owned())
                .collect()
        } else {
            vec![self.root.clone()]
        };
        let report =
            crate::scanner::scan_with_vault(&roots, options, &cancel, self.enrollment.vault)?;
        if !report.inventory_complete()
            || report
                .projects
                .iter()
                .any(|project| crate::within(&project.path, &self.vault_path))
        {
            return Err(
                "Managed scanner coverage or vault isolation could not be verified.".into(),
            );
        }
        self.view_with_options(options)
    }

    pub fn prepare(&self, action: Action, selected: Vec<usize>) -> Result<Selection> {
        self.prepare_with_options(action, selected, &ScanOptions::default())
    }

    pub fn prepare_with_options(
        &self,
        action: Action,
        mut selected: Vec<usize>,
        options: &ScanOptions,
    ) -> Result<Selection> {
        if action == Action::Remove && !self.allow_removal {
            return Err(
                "Permanent removal is unavailable in the installed-app qualification.".into(),
            );
        }
        selected.sort_unstable();
        if selected.is_empty()
            || selected.len() > SLOTS.len()
            || selected.windows(2).any(|pair| pair[0] == pair[1])
        {
            return Err("Select a bounded set of distinct enrolled items.".into());
        }
        let rows = self.view_with_options(options)?;
        let mut plans = Vec::with_capacity(selected.len());
        for id in selected {
            let item = rows.get(id).ok_or("Unknown enrolled item.")?;
            if !item.actions.contains(&action) {
                return Err(item
                    .refusal
                    .clone()
                    .unwrap_or_else(|| "Current evidence does not permit that operation.".into())
                    .into());
            }
            let member = &self.members[id];
            member.cancelled.store(false, Ordering::Release);
            let plan = match action {
                Action::Quarantine => Some(member.review(Direction::Move, options)?),
                Action::Restore => {
                    Some(member.review(Direction::Restore, &ScanOptions::default())?)
                }
                Action::Remove => None,
            };
            plans.push((id, plan));
        }
        Ok(Selection {
            area: self.enrollment.root,
            action,
            plans,
            issued: Instant::now(),
        })
    }

    pub fn execute(
        &self,
        selection: Approved<Selection>,
        cancel: &AtomicBool,
        progress: impl FnMut(Update),
    ) -> Result<()> {
        self.execute_with_policy(selection, cancel, progress, || true)
    }

    pub fn execute_with_policy(
        &self,
        selection: Approved<Selection>,
        cancel: &AtomicBool,
        mut progress: impl FnMut(Update),
        current_policy: impl Fn() -> bool,
    ) -> Result<()> {
        let started = Instant::now();
        let selection = selection.consume(
            Epoch { scan: 1, policy: 1 },
            cancel.load(Ordering::Acquire),
            started,
            std::time::Duration::from_secs(30),
        )?;
        if selection.area != self.enrollment.root {
            return Err("Approval belongs to a different enrolled area.".into());
        }
        let total = selection.plans.len();
        let action = selection.action;
        let issued = selection.issued;
        let mut completed = 0;
        let mut refused = 0;
        let mut failed = 0;
        let mut bytes = 0;
        for (index, (id, plan)) in selection.plans.into_iter().enumerate() {
            if cancel.load(Ordering::Acquire)
                || issued.elapsed() >= std::time::Duration::from_secs(30)
            {
                break;
            }
            let mut report = |state,
                              remaining,
                              completed,
                              refused,
                              failed,
                              logical_bytes,
                              measurement_available| {
                progress(Update {
                    action,
                    id,
                    state,
                    completed,
                    refused,
                    failed,
                    remaining,
                    logical_bytes,
                    measurement_available,
                    elapsed_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
                })
            };
            let member = &self.members[id];
            let outcome = (|| -> Result<(String, bool)> {
                self.verify()?;
                if !current_policy() {
                    return Err("Project protections or exclusions changed after review.".into());
                }
                if !missing(&self.root.join("revoked"))? {
                    return Err("Managed producer registration was revoked.".into());
                }
                let _root = directory(&self.root)?;
                let _vault = directory(&self.vault_path)?;
                let before = self.free_space().ok();
                let state = if let Some(plan) = plan {
                    let events = member.execute_with_gate(
                        plan.approve(),
                        || {},
                        || {},
                        |event| {
                            report(
                                event.journal_state.to_string(),
                                total - index,
                                completed,
                                refused,
                                failed,
                                bytes,
                                None,
                            )
                        },
                        || {
                            self.verify().is_ok()
                                && matches!(missing(&self.root.join("revoked")), Ok(true))
                                && current_policy()
                                && !cancel.load(Ordering::Acquire)
                        },
                    )?;
                    events
                        .last()
                        .ok_or("No committed operation result.")?
                        .journal_state
                        .to_string()
                } else {
                    self.remove(member, cancel, issued, &current_policy, || {
                        report(
                            "remove_intent".into(),
                            total - index,
                            completed,
                            refused,
                            failed,
                            bytes,
                            None,
                        )
                    })?
                };
                let measured = before.zip(self.free_space().ok()).is_some_and(|(before, after)| {
                    member.journal().and_then(|db| {
                        db.execute("INSERT INTO observation(action,before_bytes,after_bytes) VALUES(?,?,?)",
                            params![action.label(), before, after])?;
                        Ok(())
                    }).is_ok()
                });
                Ok((state, measured))
            })();
            let (state, measured) = match outcome {
                Ok((state, measured))
                    if matches!(state.as_str(), "quarantined" | "restored" | "removed") =>
                {
                    completed += 1;
                    bytes += member.registration.artifact.size;
                    (state, Some(measured))
                }
                Ok((state, measured)) if state.ends_with("refused") => {
                    refused += 1;
                    (state, Some(measured))
                }
                Ok((state, measured)) => {
                    failed += 1;
                    (state, Some(measured))
                }
                Err(reason) => {
                    failed += 1;
                    (reason.to_string(), None)
                }
            };
            report(
                state,
                total - index - 1,
                completed,
                refused,
                failed,
                bytes,
                measured,
            );
        }
        Ok(())
    }

    fn unresolved(&self) -> Result<bool> {
        for other in &self.members {
            let db = other.journal()?;
            if latest(&db)?.is_some_and(|state| state.pending() || state == State::Ambiguous)
                || disposition(&db)?
                    .as_deref()
                    .is_some_and(|value| matches!(value, "remove_intent" | "remove_ambiguous"))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn remove(
        &self,
        member: &Fixture,
        cancel: &AtomicBool,
        issued: Instant,
        current_policy: impl FnOnce() -> bool,
        after_intent: impl FnOnce(),
    ) -> Result<String> {
        if self.unresolved()? {
            return Err("An unresolved vault operation requires inspection.".into());
        }
        let mut db = member.journal()?;
        if !latest(&db)?.is_some_and(State::recorded_in_vault)
            || disposition(&db)?.is_some()
            || !self.removal_journal_verified(&db)?
        {
            return Err("A verified quarantine record is required.".into());
        }
        let live = match member.locked_pair(Direction::Restore, 0) {
            Ok(live) => live,
            Err(error) => {
                append_disposition(&mut db, "remove_refused", &error.to_string())?;
                return Ok("remove_refused".into());
            }
        };
        if stamp(&live.artifact)? != member.registration.artifact {
            return Err("The quarantined object changed.".into());
        }
        append_disposition(
            &mut db,
            "remove_intent",
            "Explicitly approved for permanent removal. Verified the committed quarantine record.",
        )?;
        after_intent();
        #[cfg(test)]
        tests::checkpoint("before-disposition");
        let held_allocation = (|| -> Result<u64> {
            let info = information!(live.artifact, FileStandardInfo, FILE_STANDARD_INFO);
            Ok(info.AllocationSize.try_into()?)
        })();
        if stamp(&live.artifact).ok().as_ref() != Some(&member.registration.artifact)
            || held_allocation.ok() != Some(member.registration.allocation_at_registration)
            || !matches!(missing(&member.original()), Ok(true))
            || self.verify().is_err()
            || member.verify_layout().is_err()
            || stamp(&live.source).ok().as_ref() != Some(&member.registration.source)
            || !matches!(missing(&self.root.join("revoked")), Ok(true))
            || !current_policy()
            || !self.removal_journal_verified(&db).unwrap_or(false)
            || issued.elapsed() >= std::time::Duration::from_secs(30)
            || cancel.load(Ordering::Acquire)
        {
            append_disposition(
                &mut db,
                "remove_refused",
                "Approval, registration, or held evidence changed before disposition.",
            )?;
            return Ok("remove_refused".into());
        }
        let info = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: the checked, exclusively held regular-file handle was opened with
        // DELETE. This is standard handle disposition, without POSIX or force flags.
        let outcome = native(unsafe {
            SetFileInformationByHandle(
                live.artifact.as_raw_handle(),
                FileDispositionInfo,
                (&raw const info).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        });
        drop(live.artifact);
        #[cfg(test)]
        tests::checkpoint("after-disposition");
        let slots = member.observations();
        let (state, detail) = match (outcome, slots) {
            (Ok(()), [Slot::Missing, Slot::Missing]) => (
                "removed",
                "Native disposition succeeded. Both held locations are now absent.",
            ),
            (Err(_), [Slot::Missing, Slot::Matching]) => (
                "remove_refused",
                "Native disposition refused. The verified item remains in quarantine.",
            ),
            _ => (
                "remove_ambiguous",
                "Disposition evidence is uncertain. Preserve remaining data for inspection.",
            ),
        };
        append_disposition(&mut db, state, detail)?;
        Ok(state.into())
    }

    fn free_space(&self) -> Result<i64> {
        let path: Vec<_> = self.volume.as_os_str().encode_wide().chain([0]).collect();
        let mut free = 0;
        // SAFETY: NUL-terminated enrolled volume root and one writable u64 output.
        native(unsafe {
            GetDiskFreeSpaceExW(
                path.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut free,
            )
        })?;
        Ok(free.try_into()?)
    }
}

/// A review is single-use and expires even when the app remains open.
pub fn make_review(selection: Selection) -> Review<Selection> {
    let issued = selection.issued;
    Review::new(selection, Epoch { scan: 1, policy: 1 }, issued)
}

fn journal_version(db: &rusqlite::Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT version FROM managed_version", [], |row| row.get(0))
}

fn disposition(db: &rusqlite::Connection) -> Result<Option<String>> {
    let mut statement = db.prepare("SELECT state FROM disposition ORDER BY seq LIMIT 4")?;
    let entries = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match entries
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        []
        | ["remove_intent" | "remove_refused"]
        | ["remove_intent", "removed" | "remove_ambiguous" | "remove_refused"] => {
            Ok(entries.last().cloned())
        }
        _ => Err("Invalid permanent-removal record.".into()),
    }
}

fn append_disposition(db: &mut rusqlite::Connection, state: &str, detail: &str) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let current = disposition(&tx)?;
    if !matches!(
        (current.as_deref(), state),
        (None, "remove_intent" | "remove_refused")
            | (
                Some("remove_intent"),
                "removed" | "remove_ambiguous" | "remove_refused"
            )
    ) {
        return Err("Invalid permanent-removal transition.".into());
    }
    tx.execute(
        "INSERT INTO disposition(after_event,state,detail) SELECT COALESCE(max(seq),0),?,? FROM event",
        params![state, detail],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
