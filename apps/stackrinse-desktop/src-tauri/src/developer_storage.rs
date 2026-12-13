use crate::{
    get_settings,
    history::{ScanTiming, Snapshot},
    history_store, lock, reserve_scan,
    settings::Result,
    Session,
};
use serde::Serialize;
use stackrinse_core::{
    storage::{
        measure_developer_storage, verified_developer_locations, DeveloperLocation, StorageKey,
        StorageReport,
    },
    ScanOptions,
};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering, Arc},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, State};

#[derive(Clone)]
pub(super) struct FreshStorage {
    pub report: Arc<StorageReport>,
    pub timing: ScanTiming,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StorageOutcome {
    #[serde(flatten)]
    report: Arc<StorageReport>,
    completed_at_ms: i64,
    history_notice: Option<String>,
    insights: stackrinse_core::insights::SharedInsights,
}

#[tauri::command]
pub(crate) async fn storage_catalog() -> Result<Vec<DeveloperLocation>> {
    tauri::async_runtime::spawn_blocking(verified_developer_locations)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) async fn scan_developer_storage(
    app: AppHandle,
    session: State<'_, Session>,
    selected: Vec<StorageKey>,
    remember: bool,
) -> Result<StorageOutcome> {
    let (cancel, lease) = reserve_scan(&app, &session)?;
    *lock(&session.storage_scan)? = None;
    let settings = get_settings(app.clone())?;
    let slot = session.scan.clone();
    let worker_lease = lease.clone();
    let (report, timing, history_notice) = tauri::async_runtime::spawn_blocking(move || {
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
        let mut report = measure_developer_storage(&selected, &options, &cancel, |event| {
            let _ = app.emit("scan-progress", event);
        })
        .map_err(|error| error.to_string())?;
        {
            let mut active = lock(&slot)?;
            if let Some(scan) = active.as_mut() {
                scan.accepting_cancel = false;
            }
            report.cancelled |= cancel.load(Ordering::Relaxed);
            report.complete &= !report.cancelled;
        }
        let timing = ScanTiming {
            completed_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64,
            duration_ms: started.elapsed().as_millis() as u64,
        };
        let history_notice = if remember && !report.cancelled {
            Snapshot::capture_storage(&report, timing)
                .and_then(|snapshot| history_store(&app)?.record(snapshot))
                .err()
                .map(|error| format!("This storage measurement could not be saved. {error}"))
        } else {
            None
        };
        Ok::<_, String>((report, timing, history_notice))
    })
    .await
    .map_err(|error| error.to_string())??;
    let report = Arc::new(report);
    if !report.cancelled {
        *lock(&session.storage_scan)? = Some(FreshStorage {
            report: report.clone(),
            timing,
        });
    }
    drop(lease);
    Ok(StorageOutcome {
        insights: stackrinse_core::insights::shared(&report),
        report,
        completed_at_ms: timing.completed_at_ms,
        history_notice,
    })
}
