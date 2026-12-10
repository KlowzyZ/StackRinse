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

pub(crate) fn handler() -> fn(tauri::ipc::Invoke<tauri::Wry>) -> bool {
    tauri::generate_handler![
        managed_open,
        managed_scan,
        managed_plan,
        managed_execute,
        managed_status,
        managed_cancel
    ]
}

const IDENTIFIER: &str = "dev.klowzy.stackrinse.managed-qualification";

#[derive(Default)]
pub(crate) struct Backend {
    session: Mutex<Session>,
    cancel: AtomicBool,
}

#[derive(Default)]
struct Session {
    area: Option<Arc<Area>>,
    pending: Option<(Uuid, Review<Selection>, ProtectionPolicy)>,
    inventory_current: bool,
    status: Status,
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
        session.pending = Some((token, managed::make_review(plan), policy));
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
    let (plan, area, policy) = {
        let mut session = lock(&backend.session)?;
        let token = Uuid::parse_str(&token).map_err(|_| "Review is stale or already used.")?;
        if session.status.running
            || session
                .pending
                .as_ref()
                .is_none_or(|(id, _, _)| token != *id)
        {
            return Err("Review is stale or already used.".into());
        }
        let (_, review, policy) = session.pending.take().expect("review token verified");
        if current_policy(&app)? != policy {
            return Err("Project protections or exclusions changed after review.".into());
        }
        let area = session
            .area
            .clone()
            .ok_or("Open the enrolled area first.")?;
        session.inventory_current = false;
        backend.cancel.store(false, Ordering::Release);
        session.status = Status {
            running: true,
            ..Status::default()
        };
        (review.approve(), area, policy)
    };
    tauri::async_runtime::spawn_blocking(move || {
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
                || current_policy(&app).is_ok_and(|current| current == policy),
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
