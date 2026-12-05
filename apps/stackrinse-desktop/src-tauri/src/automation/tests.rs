use super::*;
use model::{AlertCooldown, Schedule, ScheduleSpec};
use stackrinse_core::monitoring::{Cadence, FreeSpace, MINUTE_MS, START_WINDOW_MS};
use std::fs;

fn fixture(root: &std::path::Path) -> Profile {
    let path = root.canonicalize().unwrap().join("project");
    fs::create_dir_all(&path).unwrap();
    let scope = Scope::Folders { roots: vec![path] };
    let bindings = scope.bind(&Settings::default()).unwrap();
    Profile {
        id: 0,
        name: "Disposable".into(),
        scope,
        bindings,
        remember: true,
        schedule: None,
        last_success_at_ms: None,
    }
}

fn scheduled() -> ScheduleSpec {
    ScheduleSpec {
        cadence: Cadence::Daily,
        enabled: true,
        allow_drive_schedule: false,
    }
}

#[test]
fn restart_misses_old_windows_and_never_replays_claimed_work() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = Automation::default();
    let anchor = 1000;
    state
        .save(None, fixture(dir.path()), Some(scheduled()), anchor)
        .unwrap();
    let first = anchor + Cadence::Daily.interval();
    assert!(!state.has_due(first - 1));
    assert!(state.claim(None, first, anchor).unwrap().is_some());
    assert_eq!(state.running.unwrap().profile_id, 1);
    assert!(state.claim(None, first + 5, first + 4).unwrap().is_none());
    assert_eq!(state.events[0].status, Status::Interrupted);
    assert!(state.running.is_none());
    let resumed = first + Cadence::Daily.interval() * 10 + START_WINDOW_MS;
    assert!(!state.profiles[0].schedule.unwrap().enabled);
    assert!(!state.has_due(resumed));
    let mut profile = state.profiles[0].clone();
    profile.schedule = None;
    state
        .save(Some(1), profile, Some(scheduled()), first + 5)
        .unwrap();
    assert!(state.claim(None, resumed, anchor).unwrap().is_none());
    assert_eq!(state.events[0].status, Status::Missed);
    assert!(state.profiles[0].schedule.unwrap().next_at_ms > resumed);
    assert!(state.claim(None, resumed - 100, anchor).unwrap().is_none());
}

#[test]
fn exact_workspace_binding_refuses_membership_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut project = fixture(dir.path());
    let Scope::Folders { roots } = &project.scope else {
        unreachable!()
    };
    let mut settings = Settings::default();
    settings.workspaces.push(crate::settings::Workspace {
        id: 1,
        name: "Original".into(),
        folders: roots.clone(),
    });
    project.scope = Scope::Workspaces { ids: vec![1] };
    assert_eq!(project.scope.bind(&settings).unwrap(), project.bindings);
    settings.workspaces[0].name = "Renamed".into();
    assert_eq!(project.scope.bind(&settings).unwrap(), project.bindings);
    settings.workspaces[0].folders.clear();
    assert!(project.scope.bind(&settings).is_err());
    settings.workspaces.clear();
    assert!(project.scope.bind(&settings).is_err());
}

#[test]
fn schedules_require_separate_drive_consent_and_duplication_is_inactive() {
    let drives = Scope::Drives { volumes: vec![] };
    assert!(!model::valid_schedule(&drives, scheduled()));
    assert!(model::valid_schedule(
        &drives,
        ScheduleSpec {
            allow_drive_schedule: true,
            ..scheduled()
        }
    ));
    let dir = tempfile::tempdir().unwrap();
    let config = Store(dir.path().join("app"));
    let profile = fixture(dir.path());
    let saved = edit_automation(
        &config,
        Edit::Save {
            id: None,
            name: profile.name,
            scope: profile.scope,
            preview: profile.bindings,
            remember: true,
            schedule: Some(scheduled()),
        },
    )
    .unwrap();
    assert!(saved.profiles[0].schedule.is_some());
    let duplicated = edit_automation(
        &config,
        Edit::Duplicate {
            id: 1,
            name: "Duplicate".into(),
        },
    )
    .unwrap();
    assert!(duplicated.profiles[1].schedule.is_none());
    let paused = edit_automation(&config, Edit::Pause { id: 1 }).unwrap();
    assert!(matches!(
        paused.profiles[0].schedule,
        Some(Schedule { enabled: false, .. })
    ));
    assert!(!paused.has_due(i64::MAX / 2));
    edit_automation(&config, Edit::Remove { id: 1 }).unwrap();
    assert!(dir.path().join("project").is_dir());
}

#[test]
fn alert_episodes_deduplicate_across_dismissal_and_cooldown() {
    let mut state = Automation::default();
    let prefs = AlertPrefs {
        free_space: Some(FreeSpace {
            minimum_bytes: Some(100),
            minimum_percent: None,
        }),
        ..Default::default()
    };
    state.set_alert_preferences(prefs, 1);
    let alert = |time| {
        sample(
            AlertKind::FreeSpace,
            "volume-id",
            None,
            Some(50),
            None,
            time,
        )
    };
    state.alert(alert(1), true);
    assert_eq!(state.alerts.len(), 1);
    state.alerts[0].dismissed = true;
    state.alert(alert(500), true);
    assert!(state.alerts[0].dismissed);
    state.alert(alert(600), false);
    assert!(!state.alerts[0].active);
    state.alert(alert(700), true);
    assert!(!state.alerts[0].active);
    state.alert(alert(4_000_000), true);
    assert!(state.alerts[0].active && !state.alerts[0].dismissed);
    assert_eq!(state.alerts[0].id, 2);
    let configured = AlertPrefs {
        cooldown: AlertCooldown::TwoHours,
        ..prefs
    };
    state.set_alert_preferences(configured, 4_000_001);
    state.alert(alert(4_000_002), false);
    state.alert(alert(4_000_000 + 60 * MINUTE_MS), true);
    assert!(!state.alerts[0].active);
    state.alert(alert(4_000_000 + 120 * MINUTE_MS), true);
    assert!(state.alerts[0].active);
    assert_eq!(state.alerts[0].id, 3);
    state.set_alert_preferences(AlertPrefs::default(), 4_000_001 + 120 * MINUTE_MS);
    assert!(!state.alerts[0].active);
}

#[test]
fn legacy_settings_enable_nothing_and_conflicting_instances_cannot_open_the_slot() {
    let dir = tempfile::tempdir().unwrap();
    let config = Store(dir.path().to_owned());
    fs::write(
        dir.path().join("settings.json"),
        r#"{"appearance":"light"}"#,
    )
    .unwrap();
    assert!(config.read().unwrap().automation.is_default());
    let slot = config.inventory_lock().unwrap().unwrap();
    assert!(Store(dir.path().to_owned())
        .inventory_lock()
        .unwrap()
        .is_none());
    drop(slot);
    assert!(config.inventory_lock().unwrap().is_some());
    let mut unsupported = serde_json::to_value(config.read().unwrap().automation).unwrap();
    unsupported["version"] = 255.into();
    fs::write(
        dir.path().join("settings.json"),
        serde_json::json!({"automation":unsupported}).to_string(),
    )
    .unwrap();
    assert!(config.read().is_err());
    assert!(config.update(|_| ()).is_err());
}

#[test]
fn an_abandoned_invocation_cannot_release_a_live_workers_slot() {
    let dir = tempfile::tempdir().unwrap();
    let config = Store(dir.path().to_owned());
    let slot = Arc::new(std::sync::Mutex::new(Some(crate::ActiveScan {
        cancelled: Arc::new(AtomicBool::new(false)),
        accepting_cancel: true,
    })));
    let request = Arc::new(crate::ScanLease(
        slot.clone(),
        config.inventory_lock().unwrap().unwrap(),
    ));
    let worker = request.clone();
    drop(request);
    assert!(slot.lock().unwrap().is_some());
    assert!(config.inventory_lock().unwrap().is_none());
    drop(worker);
    assert!(slot.lock().unwrap().is_none());
    assert!(config.inventory_lock().unwrap().is_some());
}
