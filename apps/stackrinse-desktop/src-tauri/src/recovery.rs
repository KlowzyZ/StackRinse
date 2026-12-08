use crate::settings::Result;
use rusqlite::{limits::Limit, Connection, MAIN_DB};
use serde::Serialize;
use stackrinse_core::recovery::{State, JOURNAL_APPLICATION_ID, JOURNAL_VERSION};
use std::{
    fs, io,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tauri::{AppHandle, Manager};

const FILE_NAME: &str = "recovery-operations.sqlite3";
const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_EVENTS: usize = 8_192;
const RECENT_ITEMS: usize = 100;
const INVALID: &str = "The recovery journal could not be verified. Its files were preserved.";

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JournalView {
    items: Vec<Item>,
    total_items: usize,
    quarantined_bytes: u64,
    restored_bytes: u64,
    pub(crate) attention: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    operation: String,
    original: PathBuf,
    destination: PathBuf,
    artifact_identity: String,
    detection_evidence: String,
    logical_bytes: u64,
    recorded_at_ms: i64,
    state: State,
    events: Vec<Event>,
}

#[derive(Serialize)]
struct Event {
    sequence: i64,
    state: State,
    detail: String,
}

#[tauri::command]
pub(crate) async fn recovery_journal(app: AppHandle) -> Result<JournalView> {
    let root = app
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?;
    tauri::async_runtime::spawn_blocking(move || read(&root))
        .await
        .map_err(|_| INVALID.to_owned())?
}

pub(crate) fn read(root: &Path) -> Result<JournalView> {
    let path = root.join(FILE_NAME);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(JournalView::default()),
        Err(_) => return Err(INVALID.into()),
    };
    if !regular_journal(&meta) {
        return Err(INVALID.into());
    }
    // SQLite sees only an owned snapshot. It cannot reopen this pathname,
    // acquire a hot journal or create filesystem sidecars.
    let snapshot = snapshot(root, &path).map_err(|_| INVALID.to_owned())?;
    let mut db = Connection::open_in_memory().map_err(|_| INVALID.to_owned())?;
    db.deserialize_read_exact(MAIN_DB, snapshot.as_slice(), snapshot.len(), true)
        .map_err(|_| INVALID.to_owned())?;
    drop(snapshot);
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 32_768)
        .map_err(|_| INVALID.to_owned())?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA query_only=ON;")
        .map_err(|_| INVALID.to_owned())?;
    let tx = db.transaction().map_err(|_| INVALID.to_owned())?;
    inspect(&tx).map_err(|_| INVALID.to_owned())
}

fn snapshot(root: &Path, path: &Path) -> io::Result<Vec<u8>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "unverified recovery snapshot");
    let mut file = open_header(path)?;
    let meta = file.metadata()?;
    if !regular_journal(&meta) || !no_sidecars(root)? {
        return Err(invalid());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.by_ref()
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() < 100
        || bytes.len() as u64 != meta.len()
        || &bytes[..16] != b"SQLite format 3\0"
        || bytes[18..20] != [1, 1]
    {
        return Err(invalid());
    }
    file.seek(SeekFrom::Start(0))?;
    let mut buffer = [0; 8192];
    for original in bytes.chunks(buffer.len()) {
        let candidate = &mut buffer[..original.len()];
        file.read_exact(candidate)?;
        if candidate != original {
            return Err(invalid());
        }
    }
    if file.read(&mut buffer[..1])? != 0 || !no_sidecars(root)? {
        return Err(invalid());
    }
    Ok(bytes)
}

fn no_sidecars(root: &Path) -> io::Result<bool> {
    for suffix in ["journal", "wal", "shm"] {
        match fs::symlink_metadata(root.join(format!("{FILE_NAME}-{suffix}"))) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(_) => return Ok(false),
        }
    }
    Ok(true)
}

fn regular_journal(meta: &fs::Metadata) -> bool {
    let regular = meta.file_type().is_file() && meta.len() <= MAX_FILE_BYTES;
    #[cfg(windows)]
    let regular = {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        regular
            && meta.file_attributes()
                & (FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN
                    | FILE_ATTRIBUTE_REPARSE_POINT)
                == 0
    };
    regular
}

fn open_header(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        options
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

fn inspect(db: &Connection) -> std::result::Result<JournalView, Box<dyn std::error::Error>> {
    let version = db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?;
    let app = db.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))?;
    if version != JOURNAL_VERSION || app != JOURNAL_APPLICATION_ID {
        return Err("unrecognized journal".into());
    }
    let tables: i64 = db.query_row(
        "SELECT count(*) FROM pragma_table_list
         WHERE schema='main' AND type='table' AND name IN ('item','event')",
        [],
        |row| row.get(0),
    )?;
    if tables != 2 {
        return Err("unrecognized journal structure".into());
    }
    let integrity: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if integrity != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err("damaged journal".into());
    }
    let orphan: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM event e LEFT JOIN item i ON e.op=i.op WHERE i.op IS NULL)",
        [],
        |r| r.get(0),
    )?;
    if orphan {
        return Err("orphan event".into());
    }

    let mut query = db.prepare(
        "SELECT i.op,i.original,i.destination,i.bytes,i.created_ms,
                e.seq,e.state,e.detail,i.plan_version,i.generation,i.rule,i.identity,i.evidence
         FROM item i LEFT JOIN event e ON e.op=i.op
         ORDER BY i.op,e.seq LIMIT ?",
    )?;
    let mut rows = query.query([MAX_EVENTS as i64 + 1])?;
    let mut records: Vec<Item> = Vec::new();
    let mut total_events = 0;
    while let Some(row) = rows.next()? {
        total_events += 1;
        if total_events > MAX_EVENTS {
            return Err("journal exceeds the review limit".into());
        }
        let operation: String = row.get(0)?;
        let state: State = row.get::<_, String>(6)?.parse()?;
        let sequence: i64 = row.get(5)?;
        let detail: String = row.get(7)?;
        if operation.is_empty() || operation.len() > 128 || sequence < 1 {
            return Err("invalid journal record identity".into());
        }
        if records
            .last()
            .is_none_or(|item| item.operation != operation)
        {
            let original = PathBuf::from(row.get::<_, String>(1)?);
            let destination = PathBuf::from(row.get::<_, String>(2)?);
            let recorded_at_ms = row.get::<_, String>(4)?.parse::<i64>()?;
            let artifact_identity: String = row.get(11)?;
            let detection_evidence: String = row.get(12)?;
            if !original.is_absolute()
                || !destination.is_absolute()
                || original == destination
                || !(0..=8_640_000_000_000_000).contains(&recorded_at_ms)
                || row.get::<_, i64>(8)? != 1
                || row.get::<_, i64>(9)? < 1
                || row.get::<_, i64>(10)? < 1
                || artifact_identity.len() > 512
                || detection_evidence.len() > 2_048
            {
                return Err("invalid journal item".into());
            }
            records.push(Item {
                operation,
                original,
                destination,
                artifact_identity,
                detection_evidence,
                state,
                recorded_at_ms,
                logical_bytes: row.get::<_, i64>(3)?.try_into()?,
                events: Vec::new(),
            });
        }
        let item = records.last_mut().expect("record initialized");
        let previous = item.events.last();
        let expected = previous.map(|event| event.state);
        if previous.is_some_and(|event| event.sequence >= sequence)
            || !(state.can_follow(expected)
                || (expected == Some(state) && detail == "restore refused in this state"))
        {
            return Err("invalid journal event sequence".into());
        }
        item.state = state;
        item.events.push(Event {
            sequence,
            state,
            detail,
        });
    }
    records.sort_unstable_by_key(|item| {
        std::cmp::Reverse(item.events.last().expect("event recorded").sequence)
    });
    let mut view = JournalView {
        total_items: records.len(),
        ..JournalView::default()
    };
    for item in &records {
        let total = if item.state.recorded_in_vault() {
            Some(&mut view.quarantined_bytes)
        } else if item.state == State::Restored {
            Some(&mut view.restored_bytes)
        } else {
            None
        };
        if let Some(total) = total {
            *total = total
                .checked_add(item.logical_bytes)
                .ok_or("journal byte total overflow")?;
        }
        if item.state.pending()
            || matches!(
                item.state,
                State::Ambiguous
                    | State::Interrupted
                    | State::Failed
                    | State::RestoreRefused
                    | State::RestoreFailed
                    | State::RestoreInterrupted
            )
        {
            view.attention += 1;
        }
    }
    records.truncate(RECENT_ITEMS);
    view.items = records;
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use stackrinse_core::recovery::JOURNAL_SCHEMA;

    fn fixture(root: &Path) -> Connection {
        let db = Connection::open(root.join(FILE_NAME)).unwrap();
        db.execute_batch(JOURNAL_SCHEMA).unwrap();
        let source = root.join("fixture.cache");
        let vault = root.join("vault/fixture.cache");
        fs::create_dir(vault.parent().unwrap()).unwrap();
        fs::write(&source, b"fixture").unwrap();
        db.execute("INSERT INTO item VALUES('op','plan','scan',1,1,2,'42',30000,?,?, 'source-id','vault-id','object-id',7,'synthetic','fixture')",
            params![source.to_str(), vault.to_str()]).unwrap();
        db.execute_batch(
            "INSERT INTO event(op,state,detail) VALUES
             ('op','authorized','fixture selection'), ('op','move_intent','committed intent');",
        )
        .unwrap();
        fs::rename(source, vault).unwrap();
        db.execute(
            "INSERT INTO event(op,state,detail) VALUES ('op','quarantined','verified fixture')",
            [],
        )
        .unwrap();
        db
    }

    #[test]
    fn missing_journal_reads_empty_without_creating_the_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let absent = tmp.path().join("missing");
        assert_eq!(read(&absent).unwrap().total_items, 0);
        assert!(!absent.exists());
    }

    #[test]
    fn reads_actual_fixture_events_without_writes_or_claiming_physical_space() {
        let tmp = tempfile::tempdir().unwrap();
        drop(fixture(tmp.path()));
        let original = fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let view = read(tmp.path()).unwrap();
        assert_eq!(view.total_items, 1);
        assert_eq!(view.quarantined_bytes, 7);
        assert_eq!(view.restored_bytes, 0);
        assert_eq!(view.items[0].events.len(), 3);
        assert!(!view.items[0].artifact_identity.is_empty());
        assert!(!view.items[0].detection_evidence.is_empty());
        assert_eq!(fs::read(&view.items[0].destination).unwrap(), b"fixture");
        assert!(!view.items[0].original.exists());
        assert_eq!(fs::read(tmp.path().join(FILE_NAME)).unwrap(), original);
        assert!(!tmp
            .path()
            .join("recovery-operations.sqlite3-journal")
            .exists());
    }

    #[test]
    fn every_invalid_or_unsettled_record_preserves_the_fixture() {
        let tmp = tempfile::tempdir().unwrap();
        let db = fixture(tmp.path());
        db.execute(
            "INSERT INTO event(op,state,detail) VALUES ('op','restore_intent','committed')",
            [],
        )
        .unwrap();
        drop(db);
        let view = read(tmp.path()).unwrap();
        assert_eq!(view.attention, 1);
        assert_eq!(view.quarantined_bytes, 0);
        assert_eq!(view.items[0].state, State::RestoreIntent);
        let db = Connection::open(tmp.path().join(FILE_NAME)).unwrap();
        db.execute(
            "INSERT INTO event(op,state,detail) VALUES ('op','move_intent','illegal repeat')",
            [],
        )
        .unwrap();
        drop(db);
        assert!(read(tmp.path()).is_err());
        assert_eq!(
            fs::read(tmp.path().join("vault/fixture.cache")).unwrap(),
            b"fixture"
        );
        let db = Connection::open(tmp.path().join(FILE_NAME)).unwrap();
        db.execute_batch("DELETE FROM event;").unwrap();
        drop(db);
        assert!(read(tmp.path()).is_err());
        fs::write(tmp.path().join(FILE_NAME), b"corrupt").unwrap();
        assert!(read(tmp.path()).is_err());
        assert_eq!(fs::read(tmp.path().join(FILE_NAME)).unwrap(), b"corrupt");
    }

    #[test]
    fn refuses_views_instead_of_journal_tables() {
        let tmp = tempfile::tempdir().unwrap();
        let db = fixture(tmp.path());
        db.execute_batch(
            "ALTER TABLE event RENAME TO saved_event;
             CREATE VIEW event AS SELECT * FROM saved_event;",
        )
        .unwrap();
        drop(db);
        assert!(read(tmp.path()).is_err());
    }

    #[test]
    fn refuses_wal_without_creating_sidecars() {
        let tmp = tempfile::tempdir().unwrap();
        let db = fixture(tmp.path());
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
        drop(db);
        assert!(!tmp.path().join("recovery-operations.sqlite3-shm").exists());
        assert!(read(tmp.path()).is_err());
        assert!(!tmp.path().join("recovery-operations.sqlite3-shm").exists());
    }

    #[test]
    fn refuses_any_sidecar_without_reading_or_removing_it() {
        let tmp = tempfile::tempdir().unwrap();
        drop(fixture(tmp.path()));
        let before = fs::read(tmp.path().join(FILE_NAME)).unwrap();
        for suffix in ["journal", "wal", "shm"] {
            let sidecar = tmp.path().join(format!("{FILE_NAME}-{suffix}"));
            fs::write(&sidecar, b"untouched").unwrap();
            assert!(read(tmp.path()).is_err());
            assert_eq!(fs::read(&sidecar).unwrap(), b"untouched");
            assert_eq!(fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
            fs::remove_file(&sidecar).unwrap();
        }
        assert_eq!(read(tmp.path()).unwrap().total_items, 1);
    }

    #[test]
    fn historical_restore_conflict_preserves_logical_total_and_requires_attention() {
        let tmp = tempfile::tempdir().unwrap();
        let db = fixture(tmp.path());
        db.execute(
            "INSERT INTO event(op,state,detail) VALUES ('op','restore_refused','occupied slot')",
            [],
        )
        .unwrap();
        drop(db);
        fs::write(tmp.path().join("fixture.cache"), b"other owner").unwrap();
        let view = read(tmp.path()).unwrap();
        assert_eq!(view.attention, 1);
        assert_eq!(view.quarantined_bytes, 7);
        assert_eq!(view.items[0].state, State::RestoreRefused);
        assert_eq!(fs::read(&view.items[0].original).unwrap(), b"other owner");
        assert_eq!(fs::read(&view.items[0].destination).unwrap(), b"fixture");
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_journal() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        drop(fixture(data.path()));
        std::os::unix::fs::symlink(data.path().join(FILE_NAME), tmp.path().join(FILE_NAME))
            .unwrap();
        assert!(read(tmp.path()).is_err());
    }
}
