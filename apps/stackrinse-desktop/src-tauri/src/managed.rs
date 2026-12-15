//! IPC for the Windows hosted qualification build. No paths or command strings.
use crate::{lock, store, Result};
use serde::Serialize;
use stackrinse_core::{
    managed::{self, Action, Area, Item, Selection, Update},
    recovery::Review,
    ScanOptions,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

#[cfg(not(feature = "managed-shell-qualification"))]
pub(crate) fn handler() -> fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    tauri::generate_handler![
        managed_open,
        managed_scan,
        managed_plan,
        managed_discard,
        managed_execute,
        managed_status,
        managed_cancel
    ]
}

#[cfg(feature = "managed-shell-qualification")]
pub(crate) fn shell_handler() -> fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    tauri::generate_handler![
        #[cfg(feature = "managed-preview")]
        managed_preview_prepare,
        managed_shell_recovery,
        managed_shell_review,
        managed_discard,
        managed_execute,
        managed_status,
        managed_cancel
    ]
}

#[cfg(not(feature = "managed-shell-qualification"))]
const IDENTIFIER: &str = "dev.klowzy.stackrinse.managed-qualification";
#[cfg(feature = "managed-shell-qualification")]
const IDENTIFIER: &str = if cfg!(feature = "managed-preview") {
    "dev.klowzy.stackrinse.experimental-preview"
} else if cfg!(feature = "managed-disposition-qualification") {
    "dev.klowzy.stackrinse.disposition-qualification"
} else {
    "dev.klowzy.stackrinse.shell-qualification"
};

#[derive(Default)]
pub(crate) struct Backend {
    session: Mutex<Session>,
    cancel: AtomicBool,
    #[cfg(feature = "managed-shell-qualification")]
    picker: Mutex<Option<PickerReceipt>>,
}

#[derive(Default)]
struct Session {
    area: Option<Arc<Area>>,
    pending: Option<Pending>,
    #[cfg(not(feature = "managed-shell-qualification"))]
    inventory_current: bool,
    status: Status,
}

struct Pending {
    token: Uuid,
    review: Review<Selection>,
    policy: ProtectionPolicy,
    #[cfg(feature = "managed-shell-qualification")]
    activity: u64,
}

#[cfg(feature = "managed-shell-qualification")]
struct PickerReceipt {
    path: std::path::PathBuf,
    at: std::time::Instant,
    evidence: managed::ShellEvidence,
}

#[cfg(feature = "managed-shell-qualification")]
#[derive(Clone, Copy)]
pub(crate) struct PickedScan {
    activity: u64,
    at: std::time::Instant,
    evidence: managed::ShellEvidence,
}

#[derive(PartialEq, Eq)]
struct ProtectionPolicy {
    revision: u64,
    options: ScanOptions,
}

fn current_policy(app: &AppHandle) -> Result<ProtectionPolicy> {
    let settings = store(app)?.read()?;
    Ok(ProtectionPolicy {
        revision: settings.review_policy_version,
        options: ScanOptions {
            exclusions: settings
                .excluded_names
                .into_iter()
                .map(Into::into)
                .chain(settings.excluded_paths)
                .collect(),
            protected_projects: settings.protected_projects,
        },
    })
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    running: bool,
    cancelled: bool,
    update: Option<Update>,
    error: Option<String>,
}

impl Backend {
    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

fn backend(app: &AppHandle) -> Result<tauri::State<'_, Backend>> {
    if app.config().identifier != IDENTIFIER {
        return Err("Managed operations require the isolated qualification app profile.".into());
    }
    Ok(app.state::<Backend>())
}

fn fault(e: impl std::fmt::Display) -> String {
    e.to_string()
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(fault)?
}

#[tauri::command]
#[cfg(not(feature = "managed-shell-qualification"))]
pub(crate) async fn managed_open(app: AppHandle) -> Result<Vec<Item>> {
    blocking(move || {
        let backend = backend(&app)?;
        let mut session = lock(&backend.session)?;
        if session.status.running {
            return Err("An operation is active.".into());
        }
        let policy = current_policy(&app)?;
        if session.area.is_none() {
            let volume = env!("STACKRINSE_STAGE11_BOUND_VOLUME");
            let opened = if option_env!("STACKRINSE_STAGE12_PRACTICAL") == Some("1") {
                Area::open_practical_bound(volume, &policy.options)
            } else {
                Area::open_bound(volume)
            };
            session.area = Some(Arc::new(opened.map_err(fault)?));
        }
        session
            .area
            .as_ref()
            .expect("area initialized")
            .view_with_options(&policy.options)
            .map_err(fault)
    })
    .await
}

#[tauri::command]
#[cfg(not(feature = "managed-shell-qualification"))]
pub(crate) async fn managed_scan(app: AppHandle) -> Result<Vec<Item>> {
    blocking(move || {
        let backend = backend(&app)?;
        let mut session = lock(&backend.session)?;
        if session.status.running {
            return Err("An operation is active.".into());
        }
        session.pending = None;
        session.inventory_current = false;
        let area = session
            .area
            .as_ref()
            .ok_or("Open the enrolled area first.")?;
        let items = area
            .scan_with_options(&current_policy(&app)?.options)
            .map_err(fault)?;
        session.inventory_current = true;
        Ok(items)
    })
    .await
}

#[derive(Serialize)]
pub(crate) struct Preview {
    token: String,
    items: Vec<Item>,
}

#[tauri::command]
#[cfg(not(feature = "managed-shell-qualification"))]
pub(crate) async fn managed_plan(
    app: AppHandle,
    action: Action,
    selection: Vec<usize>,
) -> Result<Preview> {
    blocking(move || {
        let backend = backend(&app)?;
        let mut session = lock(&backend.session)?;
        if session.status.running {
            return Err("An operation is active.".into());
        }
        session.pending = None;
        if action == Action::Quarantine && !session.inventory_current {
            return Err("Run a fresh managed scan before creating a quarantine plan.".into());
        }
        let area = session
            .area
            .as_ref()
            .ok_or("Open the enrolled area first.")?;
        let policy = current_policy(&app)?;
        let items = area
            .view_with_options(&policy.options)
            .map_err(fault)?
            .into_iter()
            .filter(|item| selection.contains(&item.id))
            .collect();
        let plan = area
            .prepare_with_options(action, selection, &policy.options)
            .map_err(fault)?;
        let token = Uuid::new_v4();
        session.pending = Some(Pending {
            token,
            review: managed::make_review(plan),
            policy,
        });
        Ok(Preview {
            token: token.to_string(),
            items,
        })
    })
    .await
}

#[tauri::command]
pub(crate) async fn managed_execute(app: AppHandle, token: String) -> Result<()> {
    let backend = backend(&app)?;
    #[cfg(feature = "managed-shell-qualification")]
    let lease = inventory_lease(&app)?;
    let (plan, area, policy) = {
        let mut session = lock(&backend.session)?;
        let token = Uuid::parse_str(&token).map_err(|_| "Review is stale or already used.")?;
        if session.status.running
            || session
                .pending
                .as_ref()
                .is_none_or(|pending| token != pending.token)
        {
            return Err("Review is stale or already used.".into());
        }
        let pending = session.pending.take().expect("review token verified");
        backend.cancel.store(false, Ordering::Release);
        let desktop = app.state::<crate::Session>();
        if desktop.closing.load(Ordering::Acquire) {
            return Err("StackRinse is closing. No operation was started.".into());
        }
        #[cfg(feature = "managed-shell-qualification")]
        {
            if desktop.activity.load(Ordering::Relaxed) != pending.activity {
                return Err(
                    "A scan started or StackRinse is closing. Prepare a new review.".into(),
                );
            }
        }
        let Pending { review, policy, .. } = pending;
        if current_policy(&app)? != policy {
            return Err("Project protections or exclusions changed after review.".into());
        }
        let area = session
            .area
            .clone()
            .ok_or("Open the enrolled area first.")?;
        #[cfg(not(feature = "managed-shell-qualification"))]
        {
            session.inventory_current = false;
        }
        #[cfg(feature = "managed-shell-qualification")]
        {
            *lock(&desktop.last_scan)? = None;
        }
        session.status = Status {
            running: true,
            ..Status::default()
        };
        (review.approve(), area, policy)
    };
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(feature = "managed-shell-qualification")]
        let _lease = lease;
        let backend = app.state::<Backend>();
        let result = (|| -> Result<()> {
            let _policy_lock = store(&app)?.review_lock()?;
            area.execute_with_policy(
                plan,
                &backend.cancel,
                |update| {
                    if let Ok(mut session) = backend.session.lock() {
                        session.status.update = Some(update);
                    }
                },
                || {
                    !app.state::<crate::Session>()
                        .closing
                        .load(Ordering::Acquire)
                        && current_policy(&app).is_ok_and(|current| current == policy)
                },
            )
            .map_err(fault)
        })();
        if let Ok(mut session) = backend.session.lock() {
            session.status.running = false;
            session.status.cancelled = backend.cancel.load(Ordering::Acquire);
            session.status.error = result.err().map(fault);
        };
    });
    Ok(())
}

#[cfg(feature = "managed-shell-qualification")]
const PICKER_LIFETIME: std::time::Duration = std::time::Duration::from_secs(600);

#[cfg(feature = "managed-shell-qualification")]
pub(crate) fn record_picker(app: &AppHandle, paths: &[std::path::PathBuf]) -> Result<()> {
    let backend = backend(app)?;
    lock(&backend.session)?.pending = None;
    *lock(&backend.picker)? = match paths {
        [path] => current_policy(app)
            .ok()
            .and_then(|policy| {
                #[cfg(feature = "managed-preview")]
                {
                    Area::preview_evidence(&preview_profile(app).ok()?, path, &policy.options).ok()
                }
                #[cfg(not(feature = "managed-preview"))]
                {
                    Area::shell_evidence(BOUND_VOLUME, path, &policy.options).ok()
                }
            })
            .map(|evidence| PickerReceipt {
                path: path.clone(),
                at: std::time::Instant::now(),
                evidence,
            }),
        _ => None,
    };
    Ok(())
}

#[cfg(feature = "managed-shell-qualification")]
impl Backend {
    pub(crate) fn start_scan(
        &self,
        request: Option<&crate::ScanRequest>,
        desktop: &crate::Session,
    ) -> Result<Option<PickedScan>> {
        lock(&self.session)?.pending = None;
        let receipt = lock(&self.picker)?.take();
        Ok(receipt.and_then(|PickerReceipt { path, at, evidence }| {
            request
                .filter(|request| {
                    request.kind == stackrinse_core::ScopeKind::Folders
                        && request.roots == [path]
                        && at.elapsed() < PICKER_LIFETIME
                })
                .map(|_| PickedScan {
                    activity: desktop.activity.load(Ordering::Relaxed),
                    at,
                    evidence,
                })
        }))
    }
}

#[cfg(all(
    feature = "managed-shell-qualification",
    not(feature = "managed-preview")
))]
const BOUND_VOLUME: &str = env!("STACKRINSE_STAGE11_BOUND_VOLUME");

#[cfg(feature = "managed-preview")]
fn preview_profile(app: &AppHandle) -> Result<std::path::PathBuf> {
    app.path().app_local_data_dir().map_err(fault)
}

#[cfg(feature = "managed-preview")]
#[tauri::command]
async fn managed_preview_prepare(app: AppHandle) -> Result<Vec<std::path::PathBuf>> {
    blocking(move || {
        let backend = backend(&app)?;
        let _inventory = inventory_lease(&app)?;
        let _preferences = store(&app)?.review_lock()?;
        let mut session = lock(&backend.session)?;
        if session.status.running {
            return Err("An operation is active.".into());
        }
        let profile = preview_profile(&app)?;
        if session.area.is_none() {
            session.area = Some(Arc::new(
                Area::prepare_preview(
                    &profile,
                    &current_policy(&app)?.options,
                    include_bytes!(env!("STACKRINSE_PREVIEW_SOURCE")),
                    include_bytes!(env!("STACKRINSE_PREVIEW_BYTECODE")),
                )
                .map_err(fault)?,
            ));
        }
        Ok(Area::preview_paths(&profile))
    })
    .await
}

#[cfg(feature = "managed-shell-qualification")]
fn inventory_lease(app: &AppHandle) -> Result<std::fs::File> {
    store(app)?
        .inventory_lock()?
        .ok_or_else(|| "Wait for the active scan or operation to finish.".into())
}

#[cfg(feature = "managed-shell-qualification")]
fn open_shell(
    #[cfg(feature = "managed-preview")] app: &AppHandle,
    session: &mut Session,
    #[cfg(not(feature = "managed-preview"))] expected: Option<&managed::ShellEvidence>,
    options: &ScanOptions,
) -> Result<()> {
    if session.status.running {
        return Err("An operation is active.".into());
    }
    if session.area.is_none() {
        #[cfg(feature = "managed-preview")]
        let area = Area::open_preview(&preview_profile(app)?, options);
        #[cfg(not(feature = "managed-preview"))]
        let area = Area::open_shell_bound(
            BOUND_VOLUME,
            expected,
            options,
            cfg!(feature = "managed-disposition-qualification"),
        );
        session.area = area.map_err(fault)?.map(Arc::new);
    }
    Ok(())
}

#[cfg(feature = "managed-shell-qualification")]
#[tauri::command]
async fn managed_shell_recovery(app: AppHandle) -> Result<Vec<Item>> {
    blocking(move || {
        let backend = backend(&app)?;
        let _inventory = inventory_lease(&app)?;
        let _preferences = store(&app)?.review_lock()?;
        let mut session = lock(&backend.session)?;
        let policy = current_policy(&app)?;
        open_shell(
            #[cfg(feature = "managed-preview")]
            &app,
            &mut session,
            #[cfg(not(feature = "managed-preview"))]
            None,
            &policy.options,
        )?;
        let Some(area) = &session.area else {
            return Ok(Vec::new());
        };
        Ok(area
            .view_with_options(&policy.options)
            .map_err(fault)?
            .into_iter()
            .filter(|item| item.state != "available")
            .collect())
    })
    .await
}

#[cfg(feature = "managed-shell-qualification")]
#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum ShellReview {
    Quarantine {
        candidate: std::path::PathBuf,
    },
    Restore {
        item: usize,
    },
    #[cfg(feature = "managed-disposition-qualification")]
    Remove {
        item: usize,
    },
}

#[cfg(feature = "managed-shell-qualification")]
#[tauri::command]
async fn managed_shell_review(app: AppHandle, request: ShellReview) -> Result<Preview> {
    blocking(move || {
        let backend = backend(&app)?;
        let _inventory = inventory_lease(&app)?;
        let _preferences = store(&app)?.review_lock()?;
        let desktop = app.state::<crate::Session>();
        let activity = desktop.activity.load(Ordering::Relaxed);
        let mut session = lock(&backend.session)?;
        session.pending = None;
        let policy = current_policy(&app)?;
        let (action, item, expected) = match request {
            ShellReview::Restore { item } => (Action::Restore, item, None),
            #[cfg(feature = "managed-disposition-qualification")]
            ShellReview::Remove { item } => (Action::Remove, item, None),
            ShellReview::Quarantine { candidate } => {
                let scan = lock(&desktop.last_scan)?.clone().ok_or("Run a fresh folder scan.")?;
                #[cfg(feature = "managed-preview")]
                let (project, id) = {
                    let [project] = scan.report.scope.roots.as_slice() else {
                        return Err("Scan one disposable folder on its own.".into());
                    };
                    (project.clone(), Area::preview_index(&preview_profile(&app)?, project).map_err(fault)?)
                };
                #[cfg(not(feature = "managed-preview"))]
                let (project, id) = (Area::shell_project(BOUND_VOLUME).map_err(fault)?, 0);
                let cached = project.join("__pycache__");
                let picked = scan.picked_at.filter(|picked| picked.activity == activity && picked.at.elapsed() < PICKER_LIFETIME)
                    .ok_or("Choose the disposable project in the native folder picker and scan it again.")?;
                if scan.settings.review_policy_version != policy.revision
                    || scan.report.scope.kind != stackrinse_core::ScopeKind::Folders
                    || scan.report.scope.roots != [project.clone()]
                    || !scan.report.inventory_complete()
                    || candidate != cached
                    || !scan.report.projects.iter().any(|owner| owner.path == project && !owner.protected
                        && owner.candidates.iter().any(|artifact| artifact.path == cached
                            && artifact.logical_bytes == picked.evidence.logical_bytes
                            && artifact.classification == stackrinse_core::Classification::Rebuildable))
                {
                    return Err("Choose the disposable project in the folder picker, scan it on its own, and select its complete Python cache candidate.".into());
                }
                (Action::Quarantine, id, Some(picked.evidence))
            }
        };
        open_shell(
            #[cfg(feature = "managed-preview")] &app,
            &mut session,
            #[cfg(not(feature = "managed-preview"))] expected.as_ref(),
            &policy.options,
        )?;
        let area = session.area.as_ref().ok_or("No persisted managed operation is available.")?;
        if let Some(expected) = &expected { area.check_shell_evidence(item, expected).map_err(fault)?; }
        let rows = area.view_with_options(&policy.options).map_err(fault)?.into_iter().filter(|row| row.id == item).collect();
        let plan = area.prepare_with_options(action, vec![item], &policy.options).map_err(fault)?;
        let token = Uuid::new_v4();
        session.pending = Some(Pending { token, review: managed::make_review(plan), policy, activity });
        Ok(Preview { token: token.to_string(), items: rows })
    }).await
}

#[tauri::command]
fn managed_discard(app: AppHandle, token: String) -> Result<()> {
    let token = Uuid::parse_str(&token).map_err(fault)?;
    let backend = backend(&app)?;
    let mut session = lock(&backend.session)?;
    if session
        .pending
        .as_ref()
        .is_some_and(|pending| pending.token == token)
    {
        session.pending = None;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn managed_status(app: AppHandle) -> Result<Status> {
    let backend = backend(&app)?;
    let session = lock(&backend.session)?;
    Ok(session.status.clone())
}

#[tauri::command]
pub(crate) fn managed_cancel(app: AppHandle) -> Result<()> {
    backend(&app)?.cancel();
    Ok(())
}
