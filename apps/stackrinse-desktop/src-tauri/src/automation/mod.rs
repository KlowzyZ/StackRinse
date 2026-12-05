//! Profiles and automation write only settings and inventory history. They
//! never populate the session's interactive scan or dry-run authorization.
pub(crate) mod model;

use crate::{
    history::{ScanTiming, Snapshot},
    history_store, lock, recovery, reserve_scan,
    settings::{Result, Settings, Store},
    store, Session, Slot,
};
use model::{
    Alert, AlertKind, AlertPrefs, Automation, Event, Profile, ScheduleSpec, Scope, Status,
    ALERT_INTERVAL,
};
use serde::Deserialize;
use stackrinse_core::{
    monitoring::growth,
    storage::{measure_developer_storage, ProfileRoot},
    volumes::{self, DriveKind},
    ScanOptions,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, State};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Edit {
    Save {
        id: Option<u64>,
        name: String,
        scope: Scope,
        remember: bool,
        schedule: Option<ScheduleSpec>,
        preview: Vec<ProfileRoot>,
    },
    Rename {
        id: u64,
        name: String,
    },
    Duplicate {
        id: u64,
        name: String,
    },
    Remove {
        id: u64,
    },
    Pause {
        id: u64,
    },
    Alerts {
        preferences: AlertPrefs,
    },
    Dismiss {
        id: u64,
    },
}

#[tauri::command]
pub(crate) async fn automation_state(app: AppHandle) -> Result<Arc<Automation>> {
    tauri::async_runtime::spawn_blocking(move || Ok(store(&app)?.read()?.automation))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn automation_preview(app: AppHandle, scope: Scope) -> Result<Vec<ProfileRoot>> {
    tauri::async_runtime::spawn_blocking(move || scope.bind(&store(&app)?.read()?))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn automation_edit(app: AppHandle, edit: Edit) -> Result<Arc<Automation>> {
    tauri::async_runtime::spawn_blocking(move || edit_automation(&store(&app)?, edit))
        .await
        .map_err(|e| e.to_string())?
}

fn edit_automation(store: &Store, edit: Edit) -> Result<Arc<Automation>> {
    let now = now_ms();
    let result = store.try_update(|settings| {
        let binding = match &edit {
            Edit::Save { scope, preview, .. } => {
                let latest = scope.bind(settings)?;
                if &latest != preview {
                    return Err(
                        "The location changed after review. Review the exact scope again.".into(),
                    );
                }
                latest
            }
            _ => Vec::new(),
        };
        let model = Arc::make_mut(&mut settings.automation);
        match edit {
            Edit::Save {
                id,
                name,
                scope,
                remember,
                schedule,
                ..
            } => {
                model.save(
                    id,
                    Profile {
                        id: 0,
                        name: name.trim().to_owned(),
                        scope,
                        bindings: binding,
                        remember,
                        schedule: None,
                        last_success_at_ms: None,
                    },
                    schedule,
                    now,
                )?;
            }
            Edit::Rename { id, name } => {
                model.ensure_editable(id)?;
                model.profile_mut(id)?.name = name.trim().into();
            }
            Edit::Duplicate { id, name } => {
                let mut duplicate = model.profile(id)?.clone();
                duplicate.name = name.trim().into();
                duplicate.last_success_at_ms = None;
                model.save(None, duplicate, None, now)?;
            }
            Edit::Remove { id } => {
                model.ensure_editable(id)?;
                model.profile(id)?;
                model.profiles.retain(|profile| profile.id != id);
                model.events.retain(|event| event.profile_id != id);
                model
                    .alerts
                    .retain(|alert| alert.subject != profile_subject(id));
            }
            Edit::Pause { id } => {
                model.ensure_editable(id)?;
                if let Some(schedule) = &mut model.profile_mut(id)?.schedule {
                    schedule.enabled = false;
                }
            }
            Edit::Alerts { preferences } => model.set_alert_preferences(preferences, now),
            Edit::Dismiss { id } => {
                if let Some(alert) = model.alerts.iter_mut().find(|alert| alert.id == id) {
                    alert.dismissed = true;
                }
            }
        }
        Ok(())
    })?;
    Ok(result.automation)
}

fn profile_subject(id: u64) -> String {
    format!("profile:{id}")
}

fn sample(
    kind: AlertKind,
    subject: &str,
    detail: Option<String>,
    value: Option<u64>,
    history_id: Option<i64>,
    now: i64,
) -> Alert {
    Alert {
        id: 0,
        kind,
        subject: subject.into(),
        at_ms: now,
        active: false,
        dismissed: false,
        value,
        detail,
        history_id,
    }
}

fn periodic(app: &AppHandle, store: &Store, now: i64) -> Result<Arc<Automation>> {
    let initial = store.read()?.automation;
    if !initial.alert_prefs.periodic() || now < initial.next_check_at_ms {
        return Ok(initial);
    }
    let mut claimed = None;
    let current = store.try_update(|settings| {
        let model = &mut settings.automation;
        if model.alert_prefs.periodic() && now >= model.next_check_at_ms {
            let model = Arc::make_mut(model);
            model.next_check_at_ms = now.saturating_add(ALERT_INTERVAL);
            claimed = Some(model.alert_prefs);
        }
        Ok(())
    })?;
    let Some(prefs) = claimed else {
        return Ok(current.automation);
    };
    let drives = prefs.free_space.map(|_| volumes::volumes());
    let journal = prefs.recovery.then(|| {
        let root = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
        recovery::read(&root)
    });
    Ok(store
        .try_update(|settings| {
            let model = Arc::make_mut(&mut settings.automation);
            if model.alert_prefs != prefs {
                return Ok(());
            }
            model.monitor_notice = None;
            if let (Some(limits), Some(drives)) = (prefs.free_space, drives) {
                match drives {
                    Ok(inventory) if inventory.supported => {
                        for volume in inventory.volumes {
                            if volume.kind != DriveKind::Fixed {
                                continue;
                            }
                            let (Some(identity), Some(available), Some(total)) =
                                (volume.selection, volume.available, volume.total)
                            else {
                                continue;
                            };
                            if let Some(low) = limits.low(available, total) {
                                model.alert(
                                    sample(
                                        AlertKind::FreeSpace,
                                        &identity.id,
                                        Some(volume.root.display().to_string()),
                                        Some(available),
                                        None,
                                        now,
                                    ),
                                    low,
                                );
                            }
                        }
                    }
                    Ok(_) => {
                        model.monitor_notice =
                            Some("Native drive-space monitoring is available on Windows.".into())
                    }
                    Err(_) => {
                        model.monitor_notice =
                            Some("Drive-space measurements are temporarily unavailable.".into())
                    }
                }
            }
            match journal {
                Some(Ok(view)) => model.alert(
                    sample(
                        AlertKind::Recovery,
                        "journal",
                        None,
                        Some(view.attention as u64),
                        None,
                        now,
                    ),
                    view.attention > 0,
                ),
                Some(Err(_)) => {
                    model.monitor_notice =
                        Some("Recovery journal evidence is temporarily unavailable.".into())
                }
                None => (),
            }
            Ok(())
        })?
        .automation)
}

#[tauri::command]
pub(crate) async fn automation_run(
    app: AppHandle,
    session: State<'_, Session>,
    profile_id: Option<u64>,
) -> Result<Arc<Automation>> {
    if session.closing.load(Ordering::Acquire) {
        return Err("StackRinse is closing.".into());
    }
    let now = now_ms();
    let config = store(&app)?;
    let initial = config.read()?.automation;
    if profile_id.is_none() && !initial.has_due(now) {
        return tauri::async_runtime::spawn_blocking(move || periodic(&app, &config, now))
            .await
            .map_err(|e| e.to_string())?;
    }
    let (cancel, lease) = match reserve_scan(&app, &session) {
        Ok(active) => active,
        Err(error) if profile_id.is_none() && error == "A scan is already running." => {
            return Ok(initial)
        }
        Err(error) => return Err(error),
    };
    let opened = session.opened_at_ms;
    let slot = session.scan.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        let mut claimed = None;
        let current = config.try_update(|settings| {
            claimed = Arc::make_mut(&mut settings.automation).claim(profile_id, now, opened)?;
            Ok(())
        })?;
        let Some(profile) = claimed else {
            return Ok(current.automation);
        };
        let outcome = measure(&app, &config, &current, &profile, &cancel, &slot);
        finish(&config, &profile, profile_id.is_none(), outcome, now_ms())
    })
    .await
    .map_err(|e| e.to_string())?
}

struct Outcome {
    status: Status,
    detail: Option<String>,
    logical_bytes: Option<u64>,
    history_id: Option<i64>,
    baseline: Option<u64>,
}

impl Outcome {
    fn stop(status: Status, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: Some(detail.into()),
            logical_bytes: None,
            history_id: None,
            baseline: None,
        }
    }
}

fn measure(
    app: &AppHandle,
    config: &Store,
    settings: &Settings,
    profile: &Profile,
    cancel: &AtomicBool,
    slot: &Slot,
) -> Outcome {
    let unavailable = || {
        Outcome::stop(Status::Unavailable, "A saved location changed or could not be verified. Review the exact scope before trying again.")
    };
    if !profile
        .scope
        .bind(settings)
        .is_ok_and(|roots| roots == profile.bindings)
    {
        return unavailable();
    }
    let options = ScanOptions {
        exclusions: settings
            .excluded_names
            .iter()
            .map(PathBuf::from)
            .chain(settings.excluded_paths.iter().cloned())
            .collect(),
        protected_projects: settings.protected_projects.clone(),
    };
    let start = Instant::now();
    let progress = |progress| {
        let _ = app.emit("scan-progress", progress);
    };
    let storage = matches!(&profile.scope, Scope::Storage { .. });
    let report = match &profile.scope {
        Scope::Storage { locations } => {
            measure_developer_storage(locations, &options, cancel, progress)
                .map(Inventory::Storage)
                .map_err(|e| e.to_string())
        }
        _ => {
            let roots: Vec<_> = profile
                .bindings
                .iter()
                .map(|root| root.path.clone())
                .collect();
            stackrinse_core::scan_scoped(
                &roots,
                &options,
                profile.scope.scan_kind(),
                cancel,
                progress,
            )
            .map(Inventory::Projects)
            .map_err(|e| e.to_string())
        }
    };
    if let Ok(mut active) = lock(slot) {
        if let Some(active) = active.as_mut() {
            active.accepting_cancel = false;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Outcome::stop(
            Status::Cancelled,
            "The measurement was cancelled and excluded from history.",
        );
    }
    let report = match report {
        Ok(report) => report,
        Err(error) => return Outcome::stop(Status::Failed, bounded_error(&error)),
    };
    let Ok(latest) = config.read() else {
        return Outcome::stop(
            Status::Failed,
            "Could not verify the current protection settings.",
        );
    };
    if latest.review_policy_version != settings.review_policy_version {
        return Outcome::stop(
            Status::Partial,
            "Protection or exclusions changed during the run. Results were discarded.",
        );
    }
    if !profile
        .scope
        .bind(&latest)
        .is_ok_and(|roots| roots == profile.bindings)
    {
        return unavailable();
    }
    let (logical, complete) = report.observation();
    let mut outcome = Outcome {
        status: if complete {
            Status::Complete
        } else {
            Status::Partial
        },
        detail: (!complete).then(|| "The scope returned an incomplete measurement.".into()),
        logical_bytes: Some(logical),
        history_id: None,
        baseline: None,
    };
    if profile.remember {
        let timing = ScanTiming {
            completed_at_ms: now_ms(),
            duration_ms: start.elapsed().as_millis() as u64,
        };
        let prefs = latest.automation.alert_prefs;
        let compare = if storage {
            prefs.storage_growth.is_some()
        } else {
            prefs.project_growth.is_some()
        };
        match report
            .snapshot(timing)
            .and_then(|snapshot| snapshot.bind_profile_roots(&profile.bindings))
            .and_then(|snapshot| history_store(app)?.record_observation(snapshot, compare))
        {
            Ok((id, baseline)) => {
                outcome.history_id = Some(id);
                outcome.baseline = baseline;
            }
            Err(_) => {
                outcome.status = Status::Failed;
                outcome.detail =
                    Some("Storage was measured, but the history record could not be saved.".into());
            }
        }
    }
    outcome
}

fn bounded_error(error: &str) -> String {
    error
        .chars()
        .filter(|character| !character.is_control())
        .take(300)
        .collect()
}

enum Inventory {
    Projects(stackrinse_core::Report),
    Storage(stackrinse_core::storage::StorageReport),
}

impl Inventory {
    fn observation(&self) -> (u64, bool) {
        match self {
            Self::Projects(report) => (report.totals().logical_bytes, report.inventory_complete()),
            Self::Storage(report) => (
                report.unique_logical_bytes,
                report.complete && !report.cancelled,
            ),
        }
    }

    fn snapshot(&self, timing: ScanTiming) -> Result<Snapshot> {
        match self {
            Self::Projects(report) => Snapshot::capture(report, timing),
            Self::Storage(report) => Snapshot::capture_storage(report, timing),
        }
    }
}

fn finish(
    config: &Store,
    profile: &Profile,
    scheduled: bool,
    outcome: Outcome,
    now: i64,
) -> Result<Arc<Automation>> {
    let status = outcome.status;
    Ok(config
        .try_update(|settings| {
            let model = Arc::make_mut(&mut settings.automation);
            model.running = None;
            if status == Status::Complete {
                model.profile_mut(profile.id)?.last_success_at_ms = Some(now);
            }
            let subject = profile_subject(profile.id);
            if scheduled
                && (status == Status::Complete
                    || matches!(
                        status,
                        Status::Failed | Status::Unavailable | Status::Partial
                    ))
            {
                model.alert(
                    sample(
                        AlertKind::Failure,
                        &subject,
                        outcome.detail.clone(),
                        None,
                        None,
                        now,
                    ),
                    status != Status::Complete,
                );
            }
            let (kind, threshold) = if matches!(profile.scope, Scope::Storage { .. }) {
                (AlertKind::StorageGrowth, model.alert_prefs.storage_growth)
            } else {
                (AlertKind::ProjectGrowth, model.alert_prefs.project_growth)
            };
            if let (Status::Complete, Some(before), Some(after), Some(minimum)) =
                (status, outcome.baseline, outcome.logical_bytes, threshold)
            {
                let delta = growth(before, after, minimum);
                model.alert(
                    sample(kind, &subject, None, delta, outcome.history_id, now),
                    delta.is_some(),
                );
            }
            model.event(Event {
                profile_id: profile.id,
                at_ms: now,
                scheduled,
                status,
                detail: outcome.detail,
                logical_bytes: outcome.logical_bytes,
                history_id: outcome.history_id,
            });
            Ok(())
        })?
        .automation)
}

#[cfg(test)]
mod tests;
