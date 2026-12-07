//! NTFS qualification probes only. No public API or project path input.
#![cfg(windows)]

#[path = "windows_handles/relative.rs"]
mod relative;

use stackrinse_core::recovery::{reconcile, Slot, State, JOURNAL_SCHEMA};
use std::{
    fs::{self, File, OpenOptions},
    io,
    mem::{offset_of, size_of},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::Storage::FileSystem::*;

fn native(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

// Concrete structure/class pairings are fixed at the call sites.
macro_rules! information {
    ($handle:expr,$class:expr,$ty:ty) => {{
        let mut info = <$ty>::default();
        // SAFETY: a live handle, writable aligned buffer, and exact structure size.
        native(unsafe {
            GetFileInformationByHandleEx(
                $handle.as_raw_handle(),
                $class,
                (&raw mut info).cast(),
                size_of::<$ty>() as u32,
            )
        })?;
        info
    }};
}

fn open(path: &Path, directory: bool, access: u32) -> io::Result<File> {
    open_with_share(path, directory, access, FILE_SHARE_READ)
}

fn open_with_share(path: &Path, directory: bool, access: u32, sharing: u32) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(access)
        .share_mode(sharing)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let tag = information!(file, FileAttributeTagInfo, FILE_ATTRIBUTE_TAG_INFO);
    let standard = information!(file, FileStandardInfo, FILE_STANDARD_INFO);
    if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || standard.Directory != directory
        || (!directory && standard.NumberOfLinks != 1)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected kind, reparse point or link count",
        ));
    }
    Ok(file)
}

fn identity(file: &File) -> io::Result<(u64, [u8; 16])> {
    let info = information!(file, FileIdInfo, FILE_ID_INFO);
    Ok((info.VolumeSerialNumber, info.FileId.Identifier))
}

fn filesystem(file: &File) -> io::Result<String> {
    let mut name = [0u16; 64];
    // SAFETY: the filesystem name buffer is writable; optional outputs are null.
    native(unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    })?;
    Ok(String::from_utf16_lossy(
        &name[..name.iter().position(|&c| c == 0).unwrap_or(name.len())],
    ))
}

// Primitive probe only. The caller owns both private fixture parents and retains their handles.
fn rename_probe(file: &File, destination: &Path) -> io::Result<()> {
    rename_with_parent(file, None, destination)
}

fn rename_with_parent(file: &File, parent: Option<&File>, destination: &Path) -> io::Result<()> {
    assert!(parent.is_none() || destination.components().count() == 1);
    let name: Vec<u16> = destination.as_os_str().encode_wide().collect();
    let bytes = name.len() * 2;
    let len = size_of::<FILE_RENAME_INFO>() + bytes;
    // usize provides native pointer alignment, including the HANDLE member.
    let mut storage = vec![0usize; len.div_ceil(size_of::<usize>())];
    let info = storage.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: zeroed buffer includes the full header and trailing UTF-16 name.
    // Zero ReplaceIfExists requests destination exclusivity. RootDirectory
    // remains null in the existing absolute-path fixture probe.
    unsafe {
        (*info).RootDirectory = parent.map_or(null_mut(), AsRawHandle::as_raw_handle);
        (*info).FileNameLength = bytes.try_into().unwrap();
        let dst = info
            .cast::<u8>()
            .add(offset_of!(FILE_RENAME_INFO, FileName))
            .cast::<u16>();
        std::ptr::copy_nonoverlapping(name.as_ptr(), dst, name.len());
        native(SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            info.cast(),
            len.try_into().unwrap(),
        ))
    }
}

#[test]
fn ntfs_handle_rename_contention_and_collision() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let root = open(fixture.path(), true, FILE_READ_ATTRIBUTES)?;
    let fs_name = filesystem(&root)?;
    eprintln!("Windows qualification filesystem: {fs_name}");
    assert_eq!(
        fs_name, "NTFS",
        "runner filesystem requires separate qualification"
    );
    let source = fixture.path().join("source");
    let vault = fixture.path().join("vault");
    fs::create_dir(&source)?;
    fs::create_dir(&vault)?;
    let parents = [
        open(&source, true, FILE_READ_ATTRIBUTES)?,
        open(&vault, true, FILE_READ_ATTRIBUTES)?,
    ];
    let from = source.join("sample");
    let to = vault.join("sample");
    let collision = vault.join("occupied");
    fs::write(&from, b"cache")?;
    let file = open(&from, false, FILE_READ_DATA | FILE_READ_ATTRIBUTES | DELETE)?;
    let expected = identity(&file)?;
    for parent in &parents {
        assert_eq!(identity(parent)?.0, expected.0);
    }
    std::thread::scope(|scope| {
        scope
            .spawn(|| -> io::Result<()> {
                for error in [
                    OpenOptions::new().write(true).open(&from).unwrap_err(),
                    fs::rename(&from, source.join("replacement")).unwrap_err(),
                    fs::rename(&source, fixture.path().join("relocated")).unwrap_err(),
                ] {
                    assert!(matches!(error.raw_os_error(), Some(32 | 5)), "{error}");
                }
                fs::write(&collision, b"unrelated")
            })
            .join()
            .unwrap()
    })?;
    assert!(rename_probe(&file, &collision).is_err());
    assert_eq!(fs::read(&collision)?, b"unrelated");
    rename_probe(&file, &to)?;
    assert!(!from.try_exists()?);
    assert_eq!(fs::read(&to)?, b"cache");
    assert_eq!(identity(&file)?, expected);
    rename_probe(&file, &from)?;
    drop(file);
    assert_eq!(
        identity(&open(&from, false, FILE_READ_ATTRIBUTES)?)?,
        expected
    );
    assert_eq!(fs::read(&from)?, b"cache");
    assert!(!to.try_exists()?);
    Ok(())
}

#[test]
fn rejects_existing_writer_links_and_junctions() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let file = fixture.path().join("data");
    fs::write(&file, b"unrelated")?;
    let writer = OpenOptions::new().write(true).open(&file)?;
    assert_eq!(
        open(&file, false, FILE_READ_ATTRIBUTES | DELETE)
            .unwrap_err()
            .raw_os_error(),
        Some(32)
    );
    drop(writer);
    fs::hard_link(&file, fixture.path().join("alias"))?;
    assert_eq!(
        open(&file, false, FILE_READ_ATTRIBUTES).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    let target = fixture.path().join("target");
    fs::create_dir(&target)?;
    let result = std::process::Command::new("cmd.exe")
        .current_dir(fixture.path())
        .args(["/d", "/c", "mklink", "/J", "junction", "target"])
        .output()?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        open(&fixture.path().join("junction"), true, FILE_READ_ATTRIBUTES)
            .unwrap_err()
            .kind(),
        io::ErrorKind::InvalidData
    );
    match std::os::windows::fs::symlink_file(&file, fixture.path().join("symbolic")) {
        Ok(()) => assert_eq!(
            open(
                &fixture.path().join("symbolic"),
                false,
                FILE_READ_ATTRIBUTES
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::InvalidData
        ),
        Err(e) if e.raw_os_error() == Some(1314) => eprintln!("symlink privilege unavailable"),
        Err(e) => return Err(e),
    }
    assert_eq!(fs::read(file)?, b"unrelated");
    Ok(())
}

#[test]
fn replacement_between_review_and_acquisition_changes_identity() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let original = fixture.path().join("artifact");
    let saved = fixture.path().join("previous");
    fs::write(&original, b"same bytes")?;
    let reviewed = identity(&open(&original, false, FILE_READ_ATTRIBUTES)?)?;
    fs::rename(&original, &saved)?;
    fs::write(&original, b"same bytes")?;
    let replacement = open(&original, false, FILE_READ_ATTRIBUTES)?;
    assert_ne!(identity(&replacement)?, reviewed);
    assert_eq!(
        identity(&open(&saved, false, FILE_READ_ATTRIBUTES)?)?,
        reviewed
    );
    assert_eq!(
        rename_probe(&replacement, &fixture.path().join("other"))
            .unwrap_err()
            .raw_os_error(),
        Some(5)
    );
    assert_eq!(fs::read(&original)?, fs::read(&saved)?);
    assert!(!fixture.path().join("other").try_exists()?);
    Ok(())
}

#[test]
fn case_variant_destination_on_default_ntfs_preserves_both_files() -> io::Result<()> {
    let fixture = tempfile::tempdir()?;
    let dir = open(fixture.path(), true, FILE_READ_ATTRIBUTES)?;
    let mode = information!(dir, FileCaseSensitiveInfo, FILE_CASE_SENSITIVE_INFO);
    let original = fixture.path().join("sample");
    let occupied = fixture.path().join("occupied");
    fs::write(&original, b"cache")?;
    fs::write(&occupied, b"unrelated")?;
    let held = open(&original, false, FILE_READ_ATTRIBUTES | DELETE)?;
    if mode.Flags & 1 == 0 {
        assert!(rename_probe(&held, &fixture.path().join("OCCUPIED")).is_err());
    }
    assert!(fs::rename(&original, fixture.path().join("SAMPLE")).is_err());
    assert_eq!(fs::read(original)?, b"cache");
    assert_eq!(fs::read(occupied)?, b"unrelated");
    Ok(())
}

#[test]
fn probes_relative_destination_and_pinned_ancestor() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let ancestor = tmp.path().join("ancestor");
    let vault = ancestor.join("vault");
    fs::create_dir_all(&vault)?;
    let ancestor_handle = open(&ancestor, true, FILE_READ_ATTRIBUTES)?;
    let vault_handle = open(&vault, true, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)?;
    let source = tmp.path().join("source");
    fs::write(&source, b"selected contents")?;
    let file = open(&source, false, FILE_READ_ATTRIBUTES | DELETE)?;
    let expected = identity(&file)?;
    let relocated = tmp.path().join("relocated");
    assert!(fs::rename(&ancestor, &relocated).is_err());
    assert!(!relocated.try_exists()?);
    assert_eq!(
        identity(&ancestor_handle)?,
        identity(&open(&ancestor, true, FILE_READ_ATTRIBUTES)?)?
    );

    fs::write(vault.join("occupied"), b"other contents")?;
    assert!(rename_with_parent(&file, Some(&vault_handle), Path::new("occupied")).is_err());
    assert_eq!(fs::read(vault.join("occupied"))?, b"other contents");
    match rename_with_parent(&file, Some(&vault_handle), Path::new("moved")) {
        Ok(()) => {
            assert!(!source.try_exists()?);
            assert_eq!(identity(&file)?, expected);
            assert_eq!(fs::read(vault.join("moved"))?, b"selected contents");
            eprintln!("NTFS relative destination accepted and kept source identity");
        }
        Err(error) => {
            assert!(
                matches!(error.raw_os_error(), Some(5 | 50 | 87 | 123)),
                "{error}"
            );
            assert!(!vault.join("moved").try_exists()?);
            assert_eq!(fs::read(&source)?, b"selected contents");
            eprintln!("NTFS relative destination refused by native API: {error}");
        }
    }
    Ok(())
}

#[test]
fn probes_writable_mapping_after_writer_handle_closes() -> io::Result<()> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Memory::{
            CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE, PAGE_READWRITE,
        },
    };

    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("mapped-cache");
    fs::write(&path, b"AAAA")?;
    let writer = OpenOptions::new().read(true).write(true).open(&path)?;
    let mapping = unsafe {
        CreateFileMappingW(
            writer.as_raw_handle(),
            null_mut(),
            PAGE_READWRITE,
            0,
            0,
            null_mut(),
        )
    };
    assert!(!mapping.is_null(), "{}", io::Error::last_os_error());
    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, 4) };
    native(unsafe { CloseHandle(mapping) })?;
    if view.Value.is_null() {
        return Err(io::Error::last_os_error());
    }
    drop(writer);
    let probe = (|| {
        match open(&path, false, FILE_READ_DATA | FILE_READ_ATTRIBUTES | DELETE) {
            Ok(held) => {
                let before = identity(&held)?;
                // Only this four-byte app-created fixture is mapped.
                unsafe { view.Value.cast::<u8>().write_volatile(b'B') };
                assert_eq!(fs::read(&path)?, b"BAAA");
                assert_eq!(identity(&held)?, before);
                eprintln!("Existing writable view accepted writes under the held NTFS handle");
            }
            Err(error) => {
                assert!(
                    matches!(error.raw_os_error(), Some(5 | 32 | 1224)),
                    "{error}"
                );
                assert_eq!(fs::read(&path)?, b"AAAA");
                eprintln!("Writable view blocked exclusive NTFS acquisition: {error}");
            }
        }
        Ok(())
    })();
    native(unsafe { UnmapViewOfFile(view) })?;
    probe
}

#[test]
fn sparse_fixture_allocates_less_than_its_logical_length() -> io::Result<()> {
    use windows_sys::Win32::System::{Ioctl::FSCTL_SET_SPARSE, IO::DeviceIoControl};
    let tmp = tempfile::tempdir()?;
    let file = File::create_new(tmp.path().join("sparse-cache"))?;
    assert_eq!(filesystem(&file)?, "NTFS");
    let mut returned = 0;
    native(unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            null_mut(),
            0,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        )
    })?;
    file.set_len(8 * 1024 * 1024)?;
    let measured = information!(file, FileStandardInfo, FILE_STANDARD_INFO);
    assert_eq!(measured.EndOfFile, 8 * 1024 * 1024);
    assert!((0..measured.EndOfFile).contains(&measured.AllocationSize));
    eprintln!(
        "Sparse NTFS fixture: {} logical bytes, {} allocated bytes",
        measured.EndOfFile, measured.AllocationSize
    );
    Ok(())
}

#[test]
fn probes_case_sensitive_directory_if_supported() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = open(
        tmp.path(),
        true,
        FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES,
    )?;
    let mode = FILE_CASE_SENSITIVE_INFO { Flags: 1 };
    let result = native(unsafe {
        SetFileInformationByHandle(
            dir.as_raw_handle(),
            FileCaseSensitiveInfo,
            (&raw const mode).cast(),
            size_of::<FILE_CASE_SENSITIVE_INFO>() as u32,
        )
    });
    if let Err(error) = result {
        assert!(
            matches!(error.raw_os_error(), Some(1 | 5 | 50 | 87 | 1314)),
            "{error}"
        );
        eprintln!("Enabling NTFS directory case sensitivity unavailable on this runner: {error}");
        return Ok(());
    }
    assert_eq!(
        information!(dir, FileCaseSensitiveInfo, FILE_CASE_SENSITIVE_INFO).Flags & 1,
        1
    );
    fs::write(tmp.path().join("source"), b"selected")?;
    fs::write(tmp.path().join("target"), b"collision only if folded")?;
    let file = open(
        &tmp.path().join("source"),
        false,
        FILE_READ_ATTRIBUTES | DELETE,
    )?;
    let upper = tmp.path().join("TARGET");
    match rename_probe(&file, &upper) {
        Ok(()) => {
            assert_eq!(fs::read(&upper)?, b"selected");
            assert_eq!(
                fs::read(tmp.path().join("target"))?,
                b"collision only if folded"
            );
            eprintln!("Handle rename preserved distinct case-sensitive destination entries");
        }
        Err(error) => {
            assert_eq!(fs::read(tmp.path().join("source"))?, b"selected");
            assert_eq!(
                fs::read(tmp.path().join("target"))?,
                b"collision only if folded"
            );
            eprintln!("Handle rename refused case-variant target on case-sensitive NTFS: {error}");
        }
    }
    Ok(())
}

#[test]
fn journal_worker() -> Result<(), Box<dyn std::error::Error>> {
    use rusqlite::{params, Connection};
    use std::io::Write;
    let Some(parent) = std::env::var_os("STACKRINSE_WINDOWS_RECOVERY_TEST_PARENT") else {
        return Ok(());
    };
    let stop = std::env::var("STACKRINSE_WINDOWS_RECOVERY_TEST_STOP")?;
    let fixture = tempfile::tempdir_in(parent)?;
    let root = fixture.path();
    let source = root.join("original");
    let vault = root.join("quarantined");
    fs::create_dir(&source)?;
    fs::create_dir(&vault)?;
    let from = source.join("cache");
    let to = vault.join("cache");
    fs::write(&from, b"disposable NTFS cache")?;
    let file = open(&from, false, FILE_READ_ATTRIBUTES | DELETE)?;
    let (volume, object) = identity(&file)?;
    let source_id = identity(&open(&source, true, FILE_READ_ATTRIBUTES)?)?;
    let vault_id = identity(&open(&vault, true, FILE_READ_ATTRIBUTES)?)?;
    let db = Connection::open(root.join("operations.sqlite3"))?;
    db.execute_batch("PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;")?;
    db.execute_batch(JOURNAL_SCHEMA)?;
    db.execute("INSERT INTO item VALUES ('operation', 'plan', 'scan', 1, 1, 2, '1', 30000, ?, ?, ?, ?, ?, ?, 'synthetic file', 'NTFS fixture')",
        params![from.to_str(), to.to_str(), format!("{source_id:?}"), format!("{vault_id:?}"),
            format!("{volume}:{object:?}"), b"disposable NTFS cache".len() as i64])?;
    let event = |state: State| {
        db.execute(
            "INSERT INTO event(op,state,detail) VALUES ('operation', ?, 'NTFS process fixture')",
            [state.to_string()],
        )
    };
    event(State::Authorized)?;
    event(State::MoveIntent)?;
    if stop != "move_intent" {
        rename_probe(&file, &to)?;
    }
    if stop.starts_with("restore") {
        event(State::Quarantined)?;
        event(State::RestoreIntent)?;
        if stop == "restore_moved" {
            rename_probe(&file, &from)?;
        }
    }
    println!(
        "STACKRINSE_NTFS_CHECKPOINT={}",
        root.file_name().unwrap().to_string_lossy()
    );
    io::stdout().flush()?;
    // Only the parent test terminates this child. A standalone mistyped
    // invocation exits on EOF and cleans its newly-created temporary directory.
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    Ok(())
}

#[test]
fn reconciles_ntfs_intents_after_windows_process_termination(
) -> Result<(), Box<dyn std::error::Error>> {
    use rusqlite::Connection;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::mpsc,
        time::Duration,
    };
    for (stop, state, expected) in [
        ("move_intent", State::MoveIntent, State::Interrupted),
        ("move_moved", State::MoveIntent, State::Quarantined),
        (
            "restore_intent",
            State::RestoreIntent,
            State::RestoreInterrupted,
        ),
        ("restore_moved", State::RestoreIntent, State::Restored),
    ] {
        let parent = tempfile::tempdir()?;
        let mut worker = Command::new(std::env::current_exe()?)
            .args(["--exact", "journal_worker", "--nocapture"])
            .env("STACKRINSE_WINDOWS_RECOVERY_TEST_PARENT", parent.path())
            .env("STACKRINSE_WINDOWS_RECOVERY_TEST_STOP", stop)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = worker.stdout.take().unwrap();
        let (send, receive) = mpsc::channel();
        let capture = std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Some(path) = line.strip_prefix("STACKRINSE_NTFS_CHECKPOINT=") {
                    let _ = send.send(path.to_owned());
                    break;
                }
            }
        });
        let checkpoint = receive.recv_timeout(Duration::from_secs(15));
        let terminate = worker.kill();
        let status = worker.wait()?;
        capture.join().unwrap();
        let component = checkpoint?;
        terminate?;
        assert!(!status.success());
        assert!(component.starts_with(".tmp") && Path::new(&component).components().count() == 1);
        let root = parent.path().join(component);
        let connection = Connection::open(root.join("operations.sqlite3"))?;
        let integrity: String =
            connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        assert_eq!(integrity, "ok");
        let recorded: State = connection
            .query_row(
                "SELECT state FROM event ORDER BY seq DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )?
            .parse()?;
        assert_eq!(recorded, state);
        let id: String = connection.query_row("SELECT identity FROM item", [], |row| row.get(0))?;
        let observe = |slot: &Path| -> io::Result<Slot> {
            if !slot.try_exists()? {
                return Ok(Slot::Missing);
            }
            let (volume, object) = identity(&open(slot, false, FILE_READ_ATTRIBUTES)?)?;
            assert_eq!(format!("{volume}:{object:?}"), id);
            assert_eq!(fs::read(slot)?, b"disposable NTFS cache");
            Ok(Slot::Matching)
        };
        assert_eq!(
            reconcile(
                recorded,
                observe(&root.join("original/cache"))?,
                observe(&root.join("quarantined/cache"))?
            ),
            Some(expected)
        );
        assert_eq!(
            connection.query_row(
                "SELECT state FROM event ORDER BY seq DESC LIMIT 1",
                [],
                |row| row.get::<_, String>(0)
            )?,
            state.to_string()
        );
        eprintln!("Windows terminated {stop} fixture and independently observed {expected}");
    }
    Ok(())
}

#[test]
fn isolated_vhd_mounted_boundary() -> Result<(), Box<dyn std::error::Error>> {
    use std::sync::atomic::AtomicBool;
    let Some(vhd) = std::env::var_os("STACKRINSE_VHD_FIXTURE_ROOT") else {
        return Ok(());
    };
    let mount = std::path::PathBuf::from(
        std::env::var_os("STACKRINSE_VHD_FIXTURE_ALIAS").ok_or("no verified mount path")?,
    );
    let local = tempfile::tempdir()?;
    let remote = tempfile::tempdir_in(vhd)?;
    let file = local.path().join("cache");
    fs::write(&file, b"cross-volume fixture")?;
    let opened = open(&file, false, FILE_READ_ATTRIBUTES | DELETE)?;
    let target = remote.path().join("cache");
    let vhd_root = open(remote.path(), true, FILE_READ_ATTRIBUTES)?;
    assert_eq!(filesystem(&vhd_root)?, "NTFS");
    assert_ne!(identity(&opened)?.0, identity(&vhd_root)?.0);
    let rejected = rename_probe(&opened, &target).unwrap_err();
    assert_eq!(rejected.raw_os_error(), Some(17), "{rejected}");
    assert_eq!(fs::read(&file)?, b"cross-volume fixture");
    assert!(!target.try_exists()?);
    let mounted = open(&mount, true, FILE_READ_ATTRIBUTES).unwrap_err();
    assert_eq!(mounted.kind(), io::ErrorKind::InvalidData);
    let report = stackrinse_core::scan(
        std::slice::from_ref(&mount),
        &stackrinse_core::ScanOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(
        report.is_err(),
        "an explicit volume mount alias is outside folder traversal"
    );
    let scan_tree = mount.parent().ok_or("missing dedicated scan scope")?;
    assert_eq!(
        scan_tree.file_name().and_then(|name| name.to_str()),
        Some("scan-scope")
    );
    let visible = tempfile::tempdir_in(scan_tree)?;
    for fixture in [
        visible.path().join("visible-project"),
        remote.path().join("mounted-project"),
    ] {
        fs::create_dir_all(fixture.join("target"))?;
        fs::write(fixture.join("Cargo.toml"), b"[package]\nname='synthetic'")?;
        fs::write(fixture.join("target/.rustc_info.json"), b"{}")?;
    }
    let scan = |root: &Path| {
        stackrinse_core::scan(
            &[root.to_owned()],
            &stackrinse_core::ScanOptions::default(),
            &AtomicBool::new(false),
            |_| {},
        )
    };
    assert_eq!(scan(remote.path())?.projects[0].name, "mounted-project");
    let report = scan(scan_tree)?;
    assert_eq!(report.projects.len(), 1);
    assert_eq!(report.projects[0].name, "visible-project");
    eprintln!("Verified explicit and nested NTFS mount refusal and cross-volume move refusal with unchanged source.");
    Ok(())
}
