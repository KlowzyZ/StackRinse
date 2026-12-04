use crate::settings::Result;
use rusqlite::{limits::Limit, Connection, OpenFlags};
use serde::Serialize;
use stackrinse_core::recovery::{State, JOURNAL_APPLICATION_ID, JOURNAL_VERSION};
use std::{
    fs, io,
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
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
    attention: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    operation: String,
    original: PathBuf,
    destination: PathBuf,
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

fn read(root: &Path) -> Result<JournalView> {
    let path = root.join(FILE_NAME);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(JournalView::default()),
        Err(_) => return Err(INVALID.into()),
    };
    if !regular_journal(&meta) {
        return Err(INVALID.into());
    }
    #[cfg(unix)]
    // Resolve an OS-managed app-directory alias without resolving the journal itself.
    let path = root
        .canonicalize()
        .map_err(|_| INVALID.to_owned())?
        .join(FILE_NAME);
    // The fixture protocol uses a rollback journal. Reading a WAL database
    // can create shared-memory sidecars even with an SQLite read-only connection.
    let mut header = [0; 20];
    let mut header_file = open_header(&path).map_err(|_| INVALID.to_owned())?;
    if !regular_journal(&header_file.metadata().map_err(|_| INVALID.to_owned())?) {
        return Err(INVALID.into());
    }
    header_file
        .read_exact(&mut header)
        .map_err(|_| INVALID.to_owned())?;
    drop(header_file);
    if &header[..16] != b"SQLite format 3\0" || header[18..20] != [1, 1] {
        return Err(INVALID.into());
    }
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .map_err(|_| INVALID.to_owned())?;
    db.busy_timeout(Duration::from_secs(2))
        .map_err(|_| INVALID.to_owned())?;
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, 32_768)
        .map_err(|_| INVALID.to_owned())?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")
        .map_err(|_| INVALID.to_owned())?;
    let tx = db.transaction().map_err(|_| INVALID.to_owned())?;
    inspect(&tx).map_err(|_| INVALID.to_owned())
}

fn regular_journal(meta: &fs::Metadata) -> bool {
    if !meta.file_type().is_file() || meta.len() > MAX_FILE_BYTES {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    true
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
            FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        options.custom_flags(FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_OPEN_REPARSE_POINT);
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
                e.seq,e.state,e.detail,i.plan_version,i.generation,i.rule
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
            if !original.is_absolute()
                || !destination.is_absolute()
                || original == destination
                || !(0..=8_640_000_000_000_000).contains(&recorded_at_ms)
                || row.get::<_, i64>(8)? != 1
                || row.get::<_, i64>(9)? < 1
                || row.get::<_, i64>(10)? < 1
            {
                return Err("invalid journal item".into());
            }
            records.push(Item {
                operation,
                original,
                destination,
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
        if item.state.recorded_in_vault() {
            view.quarantined_bytes = view.quarantined_bytes.saturating_add(item.logical_bytes);
        } else if item.state == State::Restored {
            view.restored_bytes = view.restored_bytes.saturating_add(item.logical_bytes);
        } else if item.state.pending()
            || matches!(item.state, State::Ambiguous | State::Interrupted)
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
        let view = read(tmp.path()).unwrap();
        assert_eq!(view.attention, 1);
        assert_eq!(view.quarantined_bytes, 0);
        assert_eq!(view.items[0].state, State::RestoreIntent);
        db.execute(
            "INSERT INTO event(op,state,detail) VALUES ('op','move_intent','illegal repeat')",
            [],
        )
        .unwrap();
        assert!(read(tmp.path()).is_err());
        assert_eq!(
            fs::read(tmp.path().join("vault/fixture.cache")).unwrap(),
            b"fixture"
        );
        db.execute_batch("DELETE FROM event;").unwrap();
        assert!(read(tmp.path()).is_err());
        drop(db);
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
