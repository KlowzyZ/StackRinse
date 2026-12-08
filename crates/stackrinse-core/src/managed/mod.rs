//! Windows-only internal qualification. Public inputs are operations and fixed item ordinals.
mod fixture;
mod native;

use crate::{
    recovery::{reconcile, Approved, Epoch, Review, Slot, State},
    ScanOptions,
};
use fixture::{
    directory, latest, missing, record, stamp, Direction, Fixture, Id, Plan, Registration,
};
use native as relative;
use native::{filesystem, identity, information, native, open, open_with_share};
use rusqlite::{params, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};
use windows_sys::Win32::Storage::FileSystem::*;

pub(crate) fn directory_identity(file: &File) -> io::Result<(u64, [u8; 16])> {
    identity(file)
}

const AREA: &str = "stackrinse-stage11";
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
    members: [(Registration, Id); 2],
}

pub struct Area {
    root: PathBuf,
    volume: PathBuf,
    enrollment: Enrollment,
    members: [Fixture; 2],
    _lease: File,
    _enrollment_pin: File,
    _root_pin: fixture::Ancestors,
    _vault_pin: fixture::Ancestors,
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

fn provision(root: &Path, volume: &Path) -> Result<()> {
    fs::create_dir(root)?;
    let root_pin = directory(root)?;
    let root = root.canonicalize()?;
    let vault = root.join(VAULT);
    fs::create_dir(&vault)?;
    let vault_pin = directory(&vault)?;
    let lock = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(LEASE))?;
    let mut members = Vec::with_capacity(SLOTS.len());
    for (id, slot) in SLOTS.into_iter().enumerate() {
        let folder = root.join(slot);
        fs::create_dir(&folder)?;
        let fixture = Fixture::provision(folder, vault.join(slot), None, &source(id))?;
        fixture.journal()?.execute_batch(
            "BEGIN IMMEDIATE;
             CREATE TABLE managed_version (version INTEGER NOT NULL CHECK(version=1));
             INSERT INTO managed_version VALUES (1);
             CREATE TABLE observation (seq INTEGER PRIMARY KEY, action TEXT NOT NULL, before_bytes INTEGER NOT NULL, after_bytes INTEGER NOT NULL);
             CREATE TABLE disposition (seq INTEGER PRIMARY KEY, after_event INTEGER NOT NULL, state TEXT NOT NULL, detail TEXT NOT NULL);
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
        members: members.try_into().map_err(|_| "invalid membership count")?,
    };
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(root.join(ENROLLMENT))?;
    serde_json::to_writer(&mut file, &enrollment)?;
    file.flush()?;
    file.sync_all()?;
    Ok(())
}

impl Area {
    /// Fixed driver-owned scope. No renderer or user directory is accepted.
    pub fn open_bound(expected_volume: &str) -> Result<Self> {
        let volume = fixture_volume()?;
        if !volume_identity(&volume)?.eq_ignore_ascii_case(expected_volume) {
            return Err(
                "The disposable volume does not match the binary's qualification binding.".into(),
            );
        }
        Self::open_area(volume, AREA)
    }

    fn open_area(volume: PathBuf, scope: &str) -> Result<Self> {
        let root = volume.join(scope);
        if missing(&root)? && std::env::var("STACKRINSE_STAGE11_INITIALIZE").as_deref() == Ok("1") {
            provision(&root, &volume)?;
        }
        let root_pin = directory(&root)?;
        let root = root.canonicalize()?;
        let enrollment_pin = open(&root.join(ENROLLMENT), false, LEAF_ACCESS)?;
        let enrollment = read_enrollment(&root)?;
        if enrollment.version != 1
            || volume_identity(&volume)? != enrollment.volume
            || identity(root_pin.leaf())? != enrollment.root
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
        let [first, second] = enrollment.members.clone();
        let reopen = |slot, (registration, journal_id)| {
            Fixture::reopen(
                root.join(slot),
                root.join(VAULT).join(slot),
                registration,
                journal_id,
            )
        };
        let members = [reopen(SLOTS[0], first)?, reopen(SLOTS[1], second)?];
        let vault_pin = directory(&root.join(VAULT))?;
        let result = Self {
            root,
            volume,
            enrollment,
            members,
            _lease: lease,
            _enrollment_pin: enrollment_pin,
            _root_pin: root_pin,
            _vault_pin: vault_pin,
        };
        result.recover()?;
        Ok(result)
    }

    fn verify(&self) -> Result<()> {
        if read_enrollment(&self.root)? != self.enrollment
            || volume_identity(&self.volume)? != self.enrollment.volume
            || identity(directory(&self.root)?.leaf())? != self.enrollment.root
            || identity(directory(&self.root.join(VAULT))?.leaf())? != self.enrollment.vault
        {
            return Err("The registered producer or vault identity changed.".into());
        }
        for member in &self.members {
            member.verify_ancestry()?;
        }
        Ok(())
    }

    fn recover(&self) -> Result<()> {
        self.verify()?;
        for member in &self.members {
            let _pins = member.pin_ancestry()?;
            let mut db = member.journal()?;
            self.check_db(&db)?;
            if let Some(state) = latest(&db)?.filter(|state| state.pending()) {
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
        if db.query_row("SELECT version FROM managed_version", [], |row| {
            row.get::<_, i64>(0)
        })? != 1
        {
            return Err("Unsupported managed journal version.".into());
        }
        Ok(())
    }

    pub fn view(&self) -> Result<Vec<Item>> {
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
            let actions = if revoked {
                Vec::new()
            } else {
                match (current, removal.as_deref(), member.observations()) {
                    (None, None, [Slot::Matching, Slot::Missing]) => vec![Action::Quarantine],
                    (Some(s), None | Some("remove_refused"), [Slot::Missing, Slot::Matching]) if s.recorded_in_vault() => {
                        if unresolved || removal.is_some() { vec![Action::Restore] } else { vec![Action::Restore, Action::Remove] }
                    }
                    _ => Vec::new(),
                }
            };
            let observations = db.prepare("SELECT action, before_bytes, after_bytes FROM observation ORDER BY seq LIMIT 33")?
                .query_map([], |r| Ok(Observation { action: r.get(0)?, free_before: r.get(1)?, free_after: r.get(2)? }))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(Item { id, original: member.original(), vault: member.quarantined(), state, steps, observations,
                identity: format!("{:?}", evidence.id), sha256: evidence.digest.clone(),
                logical_bytes: evidence.size, allocated_bytes: member.registration.allocation_at_registration, actions })
        }).collect()
    }

    pub fn scan(&self) -> Result<Vec<Item>> {
        self.verify()?;
        let cancel = AtomicBool::new(false);
        let report = crate::scanner::scan_with_vault(
            std::slice::from_ref(&self.root),
            &ScanOptions::default(),
            &cancel,
            self.enrollment.vault,
        )?;
        if !report.inventory_complete()
            || report
                .projects
                .iter()
                .any(|project| crate::within(&project.path, &self.root.join(VAULT)))
        {
            return Err(
                "Managed scanner coverage or vault isolation could not be verified.".into(),
            );
        }
        self.view()
    }

    pub fn prepare(&self, action: Action, mut selected: Vec<usize>) -> Result<Selection> {
        selected.sort_unstable();
        if selected.is_empty()
            || selected.len() > SLOTS.len()
            || selected.windows(2).any(|pair| pair[0] == pair[1])
        {
            return Err("Select a bounded set of distinct enrolled items.".into());
        }
        let rows = self.view()?;
        let mut plans = Vec::with_capacity(selected.len());
        for id in selected {
            let item = rows.get(id).ok_or("Unknown enrolled item.")?;
            if !item.actions.contains(&action) {
                return Err("Current evidence does not permit that operation.".into());
            }
            let member = &self.members[id];
            member.cancelled.store(false, Ordering::Release);
            let plan = match action {
                Action::Quarantine => {
                    Some(member.review(Direction::Move, &ScanOptions::default())?)
                }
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
        mut progress: impl FnMut(Update),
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
                if !missing(&self.root.join("revoked"))? {
                    return Err("Managed producer registration was revoked.".into());
                }
                let _root = directory(&self.root)?;
                let _vault = directory(&self.root.join(VAULT))?;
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
                                && !cancel.load(Ordering::Acquire)
                        },
                    )?;
                    events
                        .last()
                        .ok_or("No committed operation result.")?
                        .journal_state
                        .to_string()
                } else {
                    self.remove(member, cancel, issued, || {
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
        after_intent: impl FnOnce(),
    ) -> Result<String> {
        if self.unresolved()? {
            return Err("An unresolved vault operation requires inspection.".into());
        }
        let mut db = member.journal()?;
        if !latest(&db)?.is_some_and(State::recorded_in_vault) || disposition(&db)?.is_some() {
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
            "Separately approved. The enrolled fixture policy permits immediate removal.",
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
