#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod automation;
mod developer_storage;
mod distribution;
mod history;
mod locations;
mod release_feed;
mod settings;

use history::{export, Comparison, Detail, HistoryIndex, HistoryStore, ScanTiming, Snapshot};
use locations::{settings_and_scope, ScanRequest};
use settings::{Appearance, RecentScan, Result, Settings, Store};
use stackrinse_core::{Plan, Report, ScanOptions, ScanScope, ScopeKind};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

struct ActiveScan {
    cancelled: Arc<AtomicBool>,
    accepting_cancel: bool,
}

type Slot = Arc<Mutex<Option<ActiveScan>>>;

#[derive(Clone)]
struct FreshScan {
    settings: Settings,
    report: Arc<Report>,
    timing: ScanTiming,
}

#[derive(Default)]
struct Session {
    scan: Slot,
    closing: AtomicBool,
    last_scan: Mutex<Option<FreshScan>>,
    opened_at_ms: i64,
    storage_scan: Mutex<Option<developer_storage::FreshStorage>>,
}

impl Session {
    fn begin_shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        if let Ok(active) = self.scan.lock() {
            if let Some(scan) = active.as_ref().filter(|scan| scan.accepting_cancel) {
                scan.cancelled.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn lock<T>(value: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    value
        .lock()
        .map_err(|_| "Application state unavailable. Restart StackRinse.".into())
}

struct ScanLease(Slot, #[allow(dead_code)] std::fs::File);
impl Drop for ScanLease {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }
}

fn store(app: &AppHandle) -> Result<Store> {
    app.path()
        .app_config_dir()
        .map(Store)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_settings(app: AppHandle) -> Result<Settings> {
    store(&app)?.read()
}

#[tauri::command]
async fn choose_root(app: AppHandle) -> Result<Settings> {
    let picker_app = app.clone();
    let selected = tauri::async_runtime::spawn_blocking(move || {
        picker_app
            .dialog()
            .file()
            .set_title("Choose a StackRinse scan folder")
            .blocking_pick_folder()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(selected) = selected else {
        return get_settings(app);
    };
    let root = selected.into_path().map_err(|e| e.to_string())?;
    // Preserve the selected spelling so core can inspect it for links at scan time.
    if !root.is_absolute() || !root.is_dir() || root.to_str().is_none() {
        return Err("Choose an accessible folder with a Unicode path.".into());
    }
    store(&app)?.update(|s| {
        if !s.roots.contains(&root) {
            s.roots.push(root);
        }
    })
}

#[tauri::command]
fn remove_root(app: AppHandle, root: PathBuf) -> Result<Settings> {
    store(&app)?.update(|s| s.roots.retain(|p| p != &root))
}

#[tauri::command]
fn set_preferences(
    app: AppHandle,
    appearance: Appearance,
    excluded_names: Vec<String>,
) -> Result<Settings> {
    store(&app)?.update(|s| {
        s.appearance = appearance;
        s.excluded_names = excluded_names;
    })
}

#[tauri::command]
fn set_project_protection(
    app: AppHandle,
    session: State<'_, Session>,
    path: PathBuf,
    protected: bool,
) -> Result<Settings> {
    if protected
        && !lock(&session.last_scan)?
            .as_ref()
            .is_some_and(|scan| scan.report.projects.iter().any(|p| p.path == path))
    {
        return Err("Select a project from the latest scan.".into());
    }
    store(&app)?.update(|s| {
        s.protected_projects.retain(|p| p != &path);
        if protected {
            s.protected_projects.push(path);
        }
    })
}

#[derive(serde::Serialize)]
struct ScanOutcome {
    #[serde(flatten)]
    report: Arc<Report>,
    scope: ScanScope,
    skipped: u64,
    #[serde(rename = "recentScans")]
    recent_scans: Vec<RecentScan>,
    #[serde(rename = "historyNotice")]
    history_notice: Option<String>,
    #[serde(rename = "completedAtMs")]
    completed_at_ms: i64,
    insights: stackrinse_core::insights::ProjectInsights,
}

fn reserve_scan(app: &AppHandle, session: &Session) -> Result<(Arc<AtomicBool>, Arc<ScanLease>)> {
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut slot = lock(&session.scan)?;
        if session.closing.load(Ordering::Acquire) {
            return Err("StackRinse is closing.".into());
        }
        if slot.is_some() {
            return Err("A scan is already running.".into());
        }
        let file = store(app)?
            .inventory_lock()?
            .ok_or("A scan is already running.")?;
        *slot = Some(ActiveScan {
            cancelled: cancelled.clone(),
            accepting_cancel: true,
        });
        Ok((cancelled, Arc::new(ScanLease(session.scan.clone(), file))))
    }
}

#[tauri::command]
async fn scan(
    app: AppHandle,
    session: State<'_, Session>,
    request: Option<ScanRequest>,
) -> Result<ScanOutcome> {
    let (cancelled, lease) = reserve_scan(&app, &session)?;
    let remember = request
        .as_ref()
        .and_then(|request| request.remember)
        .unwrap_or(true);
    let input = settings_and_scope(&app, request, &session);
    // A replacement scan invalidates the previous preview, including on failure.
    *lock(&session.last_scan)? = None;
    let (settings, current_scope) = input?;
    let scan_settings = settings.clone();
    let scan_slot = session.scan.clone();
    // Keep both locks held if the invoking window disappears while I/O is pending.
    let worker_lease = lease.clone();
    let (result, timing, history_notice, recent_scans, insights) =
        tauri::async_runtime::spawn_blocking(move || {
            let _lease = worker_lease;
            let started = Instant::now();
            let options = ScanOptions {
                exclusions: settings
                    .excluded_names
                    .into_iter()
                    .map(PathBuf::from)
                    .chain(settings.excluded_paths)
                    .collect(),
                protected_projects: settings.protected_projects,
            };
            let mut report = stackrinse_core::scan_scoped(
                &current_scope.roots,
                &options,
                current_scope.kind.clone(),
                &cancelled,
                |progress| {
                    let _ = app.emit("scan-progress", progress);
                },
            )
            .map_err(|e| e.to_string())?;
            {
                let mut slot = lock(&scan_slot)?;
                if let Some(active) = slot.as_mut() {
                    active.accepting_cancel = false;
                }
                report.cancelled |= cancelled.load(Ordering::Relaxed);
            }
            let timing = ScanTiming {
                completed_at_ms: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64,
                duration_ms: started.elapsed().as_millis() as u64,
            };
            let record =
                remember && !report.cancelled && !matches!(current_scope.kind, ScopeKind::Project);
            let history_notice = if !record {
                None
            } else {
                Snapshot::capture(&report, timing)
                    .and_then(|snapshot| history_store(&app)?.record(snapshot))
                    .err()
                    .map(|error| format!("This scan could not be saved to history. {error}"))
            };
            let mut recent_scans = settings.recent_scans;
            if record {
                if let Ok(updated) = store(&app).and_then(|store| {
                    store.update(|settings| {
                        settings.recent_scans.retain(|scan| {
                            scan.roots != current_scope.roots || scan.kind != current_scope.kind
                        });
                        settings.recent_scans.insert(0, current_scope);
                        settings.recent_scans.truncate(8);
                    })
                }) {
                    recent_scans = updated.recent_scans;
                }
            }
            let insights = stackrinse_core::insights::projects(&report);
            Ok::<_, String>((report, timing, history_notice, recent_scans, insights))
        })
        .await
        .map_err(|e| e.to_string())??;
    let result = Arc::new(result);
    if !result.cancelled {
        *lock(&session.last_scan)? = Some(FreshScan {
            settings: scan_settings,
            report: result.clone(),
            timing,
        });
    }
    drop(lease);
    Ok(ScanOutcome {
        scope: result.scope.clone(),
        skipped: result.skipped,
        recent_scans,
        report: result,
        history_notice,
        completed_at_ms: timing.completed_at_ms,
        insights,
    })
}

#[tauri::command]
async fn measure_containers(
    app: AppHandle,
    session: State<'_, Session>,
) -> Result<stackrinse_core::containers::ContainerReport> {
    let (cancel, lease) = reserve_scan(&app, &session)?;
    let flag = cancel.clone();
    let worker_lease = lease.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let _lease = worker_lease;
        stackrinse_core::containers::measure(&flag)
    })
    .await
    .map_err(|error| error.to_string())?;
    if let Some(active) = lock(&session.scan)?.as_mut() {
        active.accepting_cancel = false;
    }
    drop(lease);
    if cancel.load(Ordering::Relaxed) {
        return Err("Docker storage discovery was cancelled.".into());
    }
    result.map_err(|error| error.to_string())
}

#[tauri::command]
fn cancel_scan(session: State<'_, Session>) -> Result<bool> {
    if let Some(active) = lock(&session.scan)?
        .as_ref()
        .filter(|scan| scan.accepting_cancel)
    {
        active.cancelled.store(true, Ordering::Relaxed);
        return Ok(true);
    }
    Ok(false)
}

#[derive(serde::Serialize)]
struct ReviewSnapshot {
    #[serde(flatten)]
    plan: Plan,
    complete_inventory: bool,
    refusals: Vec<ReviewRefusal>,
}

#[derive(serde::Serialize)]
struct ReviewRefusal {
    path: PathBuf,
    reason: &'static str,
}

#[tauri::command]
async fn dry_run(
    app: AppHandle,
    session: State<'_, Session>,
    paths: Vec<PathBuf>,
) -> Result<ReviewSnapshot> {
    let current = get_settings(app)?;
    let scan = lock(&session.last_scan)?
        .clone()
        .ok_or("Scan a folder first.")?;
    selected_plan(&scan.settings, &current, &scan.report, paths)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CleanupEntry {
    time: u64,
    #[serde(flatten)]
    outcome: stackrinse_core::cleanup::Outcome,
}

/// Read only complete entries from the recent tail of the local activity log.
#[tauri::command]
fn cleanup_activity(app: AppHandle) -> Result<Vec<CleanupEntry>> {
    use std::io::{Read, Seek, SeekFrom};
    let path = app
        .path()
        .app_local_data_dir()
        .map_err(|e| e.to_string())?
        .join("cleanup-log.jsonl");
    let mut file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let start = file
        .metadata()
        .map_err(|e| e.to_string())?
        .len()
        .saturating_sub(256 * 1024);
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    file.take(256 * 1024)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    Ok(data
        .rsplit(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .take(100)
        .collect())
}

#[tauri::command]
async fn clean(
    app: AppHandle,
    session: State<'_, Session>,
    paths: Vec<PathBuf>,
    method: stackrinse_core::cleanup::Method,
) -> Result<Vec<stackrinse_core::cleanup::Outcome>> {
    let (cancel, lease) = reserve_scan(&app, &session)?;
    let policy_lock = store(&app)?.lock_settings()?;
    let current = get_settings(app.clone())?;
    let scan = lock(&session.last_scan)?
        .clone()
        .ok_or("Scan a folder first.")?;
    let review = selected_plan(&scan.settings, &current, &scan.report, paths)?;
    if review.plan.candidates().is_empty() {
        return Err("Nothing in this review can be cleaned.".into());
    }
    let worker_lease = lease.clone();
    let log = app
        .path()
        .app_local_data_dir()
        .map(|dir| dir.join("cleanup-log.jsonl"))
        .ok();
    let progress_app = app.clone();
    let outcomes = tauri::async_runtime::spawn_blocking(move || {
        let _lease = (worker_lease, policy_lock);
        let options = ScanOptions {
            exclusions: current
                .excluded_names
                .into_iter()
                .map(PathBuf::from)
                .chain(current.excluded_paths)
                .collect(),
            protected_projects: current.protected_projects,
        };
        stackrinse_core::cleanup::clean(
            &stackrinse_core::cleanup::Request {
                candidates: review.plan.candidates(),
                method,
                // The person picked each Check item in the review themselves.
                include_check: true,
                options: &options,
                log: log.as_deref(),
            },
            &cancel,
            |outcome| {
                let _ = progress_app.emit("clean-progress", outcome);
            },
        )
    })
    .await
    .map_err(|error| error.to_string())?;
    // The disk changed, so the previous scan can no longer back a review.
    *lock(&session.last_scan)? = None;
    drop(lease);
    Ok(outcomes)
}

fn history_store(app: &AppHandle) -> Result<HistoryStore> {
    app.path()
        .app_local_data_dir()
        .map(HistoryStore)
        .map_err(|error| error.to_string())
}

async fn history_call<T: Send + 'static>(
    app: AppHandle,
    action: impl FnOnce(HistoryStore) -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(move || action(history_store(&app)?))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn history_list(app: AppHandle) -> Result<HistoryIndex> {
    history_call(app, |store| store.list()).await
}

#[tauri::command]
async fn history_detail(app: AppHandle, id: i64) -> Result<Detail> {
    history_call(app, move |store| store.detail(id)).await
}

#[tauri::command]
async fn history_compare(app: AppHandle, before_id: i64, after_id: i64) -> Result<Comparison> {
    history_call(app, move |store| store.compare(before_id, after_id)).await
}

#[tauri::command]
async fn history_remove(app: AppHandle, id: i64) -> Result<()> {
    history_call(app, move |store| store.remove(id)).await
}

#[tauri::command]
async fn history_clear(app: AppHandle) -> Result<()> {
    history_call(app, |store| store.clear()).await
}

#[tauri::command]
async fn history_set_retention(app: AppHandle, count: u32) -> Result<()> {
    history_call(app, move |store| store.set_retention(count)).await
}

#[tauri::command]
async fn export_inventory(
    app: AppHandle,
    session: State<'_, Session>,
    source: export::Source,
    format: export::Format,
) -> Result<bool> {
    let fresh = if let export::Source::Fresh = source {
        Some(
            lock(&session.last_scan)?
                .clone()
                .ok_or("Run a fresh scan to export its inventory.")?,
        )
    } else {
        None
    };
    let storage = if let export::Source::DeveloperStorage = source {
        Some(
            lock(&session.storage_scan)?
                .clone()
                .ok_or("Measure developer storage before exporting.")?,
        )
    } else {
        None
    };
    tauri::async_runtime::spawn_blocking(move || {
        let snapshot = match source {
            export::Source::Fresh => {
                let scan = fresh.ok_or("Run a fresh scan to export its inventory.")?;
                Snapshot::capture(&scan.report, scan.timing)?
            }
            export::Source::DeveloperStorage => {
                let scan = storage.ok_or("Measure developer storage before exporting.")?;
                Snapshot::capture_storage(&scan.report, scan.timing)?
            }
            export::Source::History { id } => history_store(&app)?.get(id)?,
        };
        let extension = format.extension();
        let Some(selected) = app
            .dialog()
            .file()
            .set_title("Export inventory · May contain local paths")
            .set_file_name(format!("stackrinse-inventory.{extension}"))
            .add_filter(format!("{} report", extension.to_uppercase()), &[extension])
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = selected.into_path().map_err(|error| error.to_string())?;
        export::save(&path, format, source, &snapshot)?;
        Ok(true)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn selected_plan(
    previous: &Settings,
    current: &Settings,
    report: &Report,
    paths: Vec<PathBuf>,
) -> Result<ReviewSnapshot> {
    let selected: HashSet<_> = paths.into_iter().collect();
    if previous.review_policy_version != current.review_policy_version
        || previous.roots != current.roots
        || previous.excluded_names != current.excluded_names
        || previous.excluded_paths != current.excluded_paths
        || (report.scope.kind.volumes().is_some()
            && previous.protected_projects != current.protected_projects)
    {
        return Err("Scan again to use the updated locations and exclusions.".into());
    }
    let currently_protected = |path: &std::path::Path| {
        current
            .protected_projects
            .iter()
            .any(|p| stackrinse_core::within(path, p) || stackrinse_core::within(p, path))
    };
    let plan = stackrinse_core::dry_run_selected(report, |_, candidate| {
        selected.contains(&candidate.path) && !currently_protected(&candidate.path)
    });
    let mut unaccounted = selected;
    for candidate in plan.candidates() {
        unaccounted.remove(&candidate.path);
    }
    let mut refusals = Vec::new();
    for project in &report.projects {
        if unaccounted.is_empty() {
            break;
        }
        for candidate in &project.candidates {
            if unaccounted.remove(&candidate.path) {
                let reason = if report.cancelled {
                    "The scan was cancelled."
                } else if !candidate.size_complete {
                    "The candidate measurement is incomplete."
                } else if currently_protected(&candidate.path) || project.protected {
                    "The candidate overlaps a protected project."
                } else {
                    "Discovery marked this candidate as protected."
                };
                refusals.push(ReviewRefusal {
                    path: candidate.path.clone(),
                    reason,
                });
            }
        }
    }
    refusals.extend(unaccounted.into_iter().map(|path| ReviewRefusal {
        path,
        reason: "This path is outside the current candidate inventory.",
    }));
    refusals.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(ReviewSnapshot {
        plan,
        complete_inventory: report.inventory_complete(),
        refusals,
    })
}

fn main() {
    let builder = tauri::Builder::default();
    let commands: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
        get_settings,
        locations::list_volumes,
        locations::pick_folders,
        locations::inspect_folders,
        locations::edit_workspace,
        locations::open_folder,
        locations::exclude_location,
        locations::remove_location_exclusion,
        choose_root,
        remove_root,
        set_preferences,
        set_project_protection,
        scan,
        cancel_scan,
        measure_containers,
        dry_run,
        clean,
        cleanup_activity,
        automation::automation_state,
        automation::automation_preview,
        automation::automation_edit,
        automation::automation_run,
        developer_storage::storage_catalog,
        developer_storage::scan_developer_storage,
        history_list,
        history_detail,
        history_compare,
        history_remove,
        history_clear,
        history_set_retention,
        export_inventory,
        distribution::check_for_updates,
        distribution::set_update_channel,
        distribution::open_release_page,
        distribution::diagnostics_preview,
        distribution::export_diagnostics
    ];
    builder
        .manage(Session {
            opened_at_ms: automation::now_ms(),
            ..Session::default()
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(distribution::ReleaseCache::default())
        .invoke_handler(commands)
        .build(tauri::generate_context!())
        .expect("StackRinse could not start its desktop window")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested { .. } => {
                app.state::<Session>().begin_shutdown();
            }
            tauri::RunEvent::WindowEvent { label, event, .. } if label == "main" => match event {
                tauri::WindowEvent::CloseRequested { .. } => {
                    app.state::<Session>().begin_shutdown();
                    // Dispose the WebView2 controller while its parent HWND still exists.
                    #[cfg(windows)]
                    if let Some(window) = app.get_webview_window(&label) {
                        let webview: &tauri::Webview<_> = window.as_ref();
                        let _ = webview.close();
                    }
                }
                tauri::WindowEvent::Destroyed => app.exit(0),
                _ => (),
            },
            _ => (),
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn shutdown_requests_cancellation_without_releasing_the_active_lease() {
        let session = Session::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        *session.scan.lock().unwrap() = Some(ActiveScan {
            cancelled: cancelled.clone(),
            accepting_cancel: true,
        });
        session.begin_shutdown();
        session.begin_shutdown();
        assert!(session.closing.load(Ordering::Acquire));
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(session.scan.lock().unwrap().is_some());
    }

    #[test]
    fn dry_run_intersects_selection_with_inventory_and_current_protection() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let package = root.join("package");
        let artifact = package.join("__pycache__");
        fs::create_dir_all(&artifact).unwrap();
        fs::write(root.join("pyproject.toml"), "[project]\nname='sample'").unwrap();
        fs::write(package.join("sample.py"), "pass").unwrap();
        fs::write(artifact.join("sample.cpython-311.pyc"), "bytecode").unwrap();
        let settings = Settings {
            roots: vec![root],
            ..Settings::default()
        };
        let report = stackrinse_core::scan(
            &settings.roots,
            &ScanOptions::default(),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        let plan = selected_plan(
            &settings,
            &settings,
            &report,
            vec![
                artifact.clone(),
                package.join("sample.py"),
                artifact.clone(),
            ],
        )
        .unwrap();
        assert_eq!(plan.plan.candidates().len(), 1);
        assert_eq!(plan.refusals.len(), 1);
        assert_eq!(plan.refusals[0].path, package.join("sample.py"));
        assert_eq!(plan.plan.candidates()[0].path, artifact);
        assert_eq!(plan.plan.logical_bytes(), 8);
        let protected = Settings {
            protected_projects: vec![package],
            ..settings.clone()
        };
        assert!(
            selected_plan(&settings, &protected, &report, vec![artifact.clone()])
                .unwrap()
                .plan
                .candidates()
                .is_empty()
        );
        let changed = Settings {
            excluded_names: vec!["cache".into()],
            ..settings.clone()
        };
        assert!(selected_plan(&settings, &changed, &report, vec![artifact]).is_err());
    }

    #[test]
    fn every_scan_mode_refuses_cancelled_inventory_and_revoked_policy() {
        let previous = Settings::default();
        let revised = Settings {
            review_policy_version: 2,
            ..previous.clone()
        };
        let requested = std::env::temp_dir().join("history-only-path");
        for kind in [
            ScopeKind::Folders,
            ScopeKind::Project,
            ScopeKind::Workspaces { ids: vec![1] },
            ScopeKind::Drives { volumes: vec![] },
            ScopeKind::AllDrives { volumes: vec![] },
        ] {
            let report = Report {
                scope: ScanScope {
                    kind,
                    ..ScanScope::default()
                },
                cancelled: true,
                ..Report::default()
            };
            let review =
                selected_plan(&previous, &previous, &report, vec![requested.clone()]).unwrap();
            assert!(!review.complete_inventory);
            assert!(review.plan.candidates().is_empty());
            assert_eq!(review.refusals.len(), 1);
            assert!(selected_plan(&previous, &revised, &report, vec![requested.clone()]).is_err());
        }
    }
}
