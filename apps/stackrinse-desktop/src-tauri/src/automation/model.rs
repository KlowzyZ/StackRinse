use crate::settings::{Result, Settings};
use serde::{Deserialize, Serialize};
use stackrinse_core::{
    monitoring::{arrival, Arrival, Cadence, FreeSpace, MINUTE_MS},
    storage::{profile_root, verified_developer_locations, ProfileRoot, StorageKey},
    volumes::{drive_root, VolumeSelection},
    ScopeKind,
};
use std::{
    collections::HashSet,
    path::{Component, PathBuf},
};

const VERSION: u16 = 1;
const MAX_PROFILES: usize = 32;
const MAX_EVENTS: usize = 96;
const MAX_ALERTS: usize = 96;
const ROOTS: usize = 32;
pub const ALERT_INTERVAL: i64 = 5 * MINUTE_MS;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    Folders { roots: Vec<PathBuf> },
    Workspaces { ids: Vec<u64> },
    Drives { volumes: Vec<VolumeSelection> },
    Storage { locations: Vec<StorageKey> },
}

impl Scope {
    fn valid(&self) -> bool {
        match self {
            Self::Folders { roots } => {
                !roots.is_empty()
                    && roots.len() <= ROOTS
                    && roots.iter().all(|root| {
                        root.is_absolute() && !root.components().any(|c| c == Component::ParentDir)
                    })
            }
            Self::Workspaces { ids } => {
                !ids.is_empty() && ids.len() <= ROOTS && ids.iter().all(|id| *id > 0)
            }
            Self::Drives { volumes } => {
                !volumes.is_empty()
                    && volumes.len() <= 26
                    && volumes
                        .iter()
                        .all(|volume| volume.root.is_absolute() && !volume.id.is_empty())
            }
            Self::Storage { locations } => {
                !locations.is_empty()
                    && locations.len() <= ROOTS
                    && locations
                        .iter()
                        .all(|location| location.path.is_absolute() && !location.id.is_empty())
            }
        }
    }

    pub fn bind(&self, settings: &Settings) -> Result<Vec<ProfileRoot>> {
        if !self.valid() {
            return Err("Select supported locations for this profile.".into());
        }
        let mut paths = match self {
            Self::Folders { roots } => roots.clone(),
            Self::Workspaces { ids } => {
                let mut paths = Vec::new();
                for id in ids {
                    let workspace = settings
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.id == *id)
                        .ok_or("A saved workspace was removed. Review this profile's scope.")?;
                    paths.extend(workspace.folders.iter().cloned());
                }
                paths
            }
            Self::Drives { volumes } => {
                for volume in volumes {
                    drive_root(volume, true).map_err(|_| {
                        "A saved fixed drive is unavailable or its identity changed."
                    })?;
                }
                return Ok(Vec::new());
            }
            Self::Storage { locations } => {
                let catalog = verified_developer_locations().map_err(|error| error.to_string())?;
                if locations
                    .iter()
                    .any(|item| !catalog.iter().any(|entry| &entry.key == item))
                {
                    return Err(
                        "A saved developer storage location changed or is unavailable.".into(),
                    );
                }
                locations.iter().map(|item| item.path.clone()).collect()
            }
        };
        paths.sort_unstable();
        paths.dedup();
        if paths.is_empty() || paths.len() > ROOTS {
            return Err("Select between 1 and 32 distinct folders or cache roots.".into());
        }
        let mut pinned = paths
            .iter()
            .map(|root| {
                profile_root(root)
                    .map_err(|_| format!("Could not verify the saved location {}.", root.display()))
            })
            .collect::<Result<Vec<_>>>()?;
        pinned.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        pinned.dedup();
        Ok(pinned)
    }

    pub fn scan_kind(&self) -> ScopeKind {
        match self {
            Self::Workspaces { ids } => {
                let mut ids = ids.clone();
                ids.sort_unstable();
                ids.dedup();
                ScopeKind::Workspaces { ids }
            }
            Self::Drives { volumes } => {
                let mut volumes = volumes.clone();
                volumes.sort();
                volumes.dedup_by(|a, b| a.id == b.id);
                ScopeKind::Drives { volumes }
            }
            _ => ScopeKind::Folders,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScheduleSpec {
    pub cadence: Cadence,
    pub enabled: bool,
    pub allow_drive_schedule: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Schedule {
    pub cadence: Cadence,
    pub enabled: bool,
    pub allow_drive_schedule: bool,
    pub next_at_ms: i64,
}

impl Schedule {
    fn from_spec(spec: ScheduleSpec, now: i64) -> Self {
        Self {
            cadence: spec.cadence,
            enabled: spec.enabled,
            allow_drive_schedule: spec.allow_drive_schedule,
            next_at_ms: spec.cadence.next_after(now, now),
        }
    }

    fn spec(self) -> ScheduleSpec {
        ScheduleSpec {
            cadence: self.cadence,
            enabled: self.enabled,
            allow_drive_schedule: self.allow_drive_schedule,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub id: u64,
    pub name: String,
    pub scope: Scope,
    pub bindings: Vec<ProfileRoot>,
    pub remember: bool,
    pub schedule: Option<Schedule>,
    pub last_success_at_ms: Option<i64>,
}

impl Profile {
    fn valid(&self) -> bool {
        name_valid(&self.name)
            && self.scope.valid()
            && self.bindings.len() <= ROOTS
            && self.bindings.iter().all(|root| {
                root.path.is_absolute()
                    && !root.path.components().any(|c| c == Component::ParentDir)
            })
            && (self.bindings.is_empty() == matches!(self.scope, Scope::Drives { .. }))
            && self.schedule.is_none_or(|schedule| {
                valid_schedule(&self.scope, schedule.spec()) && timestamp(schedule.next_at_ms)
            })
            && self.last_success_at_ms.is_none_or(timestamp)
    }
}

pub fn name_valid(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 100 && !name.chars().any(char::is_control)
}

pub fn valid_schedule(scope: &Scope, spec: ScheduleSpec) -> bool {
    !matches!(scope, Scope::Drives { .. }) || !spec.enabled || spec.allow_drive_schedule
}

fn timestamp(ms: i64) -> bool {
    (0..=8_640_000_000_000_000).contains(&ms)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Complete,
    Partial,
    Failed,
    Unavailable,
    Cancelled,
    Missed,
    Interrupted,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Event {
    pub profile_id: u64,
    pub at_ms: i64,
    pub scheduled: bool,
    pub status: Status,
    pub detail: Option<String>,
    pub logical_bytes: Option<u64>,
    pub history_id: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Running {
    pub profile_id: u64,
    pub since_ms: i64,
    pub scheduled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertCooldown {
    #[default]
    HalfHour,
    TwoHours,
    Day,
}

impl AlertCooldown {
    fn millis(self) -> i64 {
        match self {
            Self::HalfHour => 30 * MINUTE_MS,
            Self::TwoHours => 120 * MINUTE_MS,
            Self::Day => Cadence::Daily.interval(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AlertPrefs {
    pub free_space: Option<FreeSpace>,
    pub project_growth: Option<u64>,
    pub storage_growth: Option<u64>,
    pub failures: bool,
    /// Retired with the recovery vault; kept so older settings files still load.
    pub recovery: bool,
    pub cooldown: AlertCooldown,
}

impl AlertPrefs {
    fn valid(self) -> bool {
        self.free_space.is_none_or(FreeSpace::valid)
            && self.project_growth.is_none_or(|n| n > 0)
            && self.storage_growth.is_none_or(|n| n > 0)
    }

    pub fn periodic(self) -> bool {
        self.free_space.is_some()
    }

    fn enabled(self, kind: AlertKind) -> bool {
        match kind {
            AlertKind::FreeSpace => self.free_space.is_some(),
            AlertKind::ProjectGrowth => self.project_growth.is_some(),
            AlertKind::StorageGrowth => self.storage_growth.is_some(),
            AlertKind::Failure => self.failures,
            AlertKind::Recovery => self.recovery,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    FreeSpace,
    ProjectGrowth,
    StorageGrowth,
    Failure,
    Recovery,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Alert {
    pub id: u64,
    pub kind: AlertKind,
    pub subject: String,
    pub at_ms: i64,
    pub active: bool,
    pub dismissed: bool,
    pub value: Option<u64>,
    pub detail: Option<String>,
    pub history_id: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Automation {
    version: u16,
    pub profiles: Vec<Profile>,
    pub events: Vec<Event>,
    pub running: Option<Running>,
    pub alerts: Vec<Alert>,
    pub alert_prefs: AlertPrefs,
    pub next_check_at_ms: i64,
    pub monitor_notice: Option<String>,
    next_profile_id: u64,
    next_alert_id: u64,
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            version: VERSION,
            profiles: vec![],
            events: vec![],
            running: None,
            alerts: vec![],
            alert_prefs: AlertPrefs::default(),
            next_check_at_ms: 0,
            monitor_notice: None,
            next_profile_id: 1,
            next_alert_id: 1,
        }
    }
}

impl Automation {
    pub fn is_default(&self) -> bool {
        self.profiles.is_empty()
            && self.events.is_empty()
            && self.alerts.is_empty()
            && self.running.is_none()
            && self.alert_prefs == AlertPrefs::default()
            && self.next_profile_id == 1
    }

    pub fn validate(&self) -> Result<()> {
        if self.version != VERSION
            || self.profiles.len() > MAX_PROFILES
            || self.events.len() > MAX_EVENTS
            || self.alerts.len() > MAX_ALERTS
            || !self.alert_prefs.valid()
            || !timestamp(self.next_check_at_ms)
            || self.next_profile_id == 0
            || self.next_alert_id == 0
        {
            return Err("The saved automation version or limits are unsupported.".into());
        }
        let mut ids = HashSet::new();
        if self.profiles.iter().any(|profile| {
            !profile.valid()
                || profile.id == 0
                || profile.id >= self.next_profile_id
                || !ids.insert(profile.id)
        }) || self
            .running
            .is_some_and(|run| !ids.contains(&run.profile_id) || !timestamp(run.since_ms))
            || self.events.iter().any(|event| !timestamp(event.at_ms))
            || self.alerts.iter().any(|alert| {
                !timestamp(alert.at_ms) || alert.id == 0 || alert.id >= self.next_alert_id
            })
        {
            return Err("The saved automation state is invalid.".into());
        }
        Ok(())
    }

    pub fn profile(&self, id: u64) -> Result<&Profile> {
        self.profiles
            .iter()
            .find(|profile| profile.id == id)
            .ok_or_else(|| "This profile was removed.".into())
    }

    pub fn profile_mut(&mut self, id: u64) -> Result<&mut Profile> {
        self.profiles
            .iter_mut()
            .find(|profile| profile.id == id)
            .ok_or_else(|| "This profile was removed.".into())
    }

    pub fn ensure_editable(&self, id: u64) -> Result<()> {
        if self.running.is_some_and(|run| run.profile_id == id) {
            return Err("Cancel or wait for the active profile before editing it.".into());
        }
        Ok(())
    }

    pub fn save(
        &mut self,
        id: Option<u64>,
        mut profile: Profile,
        schedule: Option<ScheduleSpec>,
        now: i64,
    ) -> Result<()> {
        if !name_valid(&profile.name)
            || schedule.is_some_and(|spec| !valid_schedule(&profile.scope, spec))
        {
            return Err(
                "Use a valid profile name and explicitly confirm recurring drive scans.".into(),
            );
        }
        profile.schedule = schedule.map(|spec| Schedule::from_spec(spec, now));
        if let Some(id) = id {
            self.ensure_editable(id)?;
            let previous = self.profile_mut(id)?;
            profile.id = id;
            if previous.scope == profile.scope && previous.bindings == profile.bindings {
                profile.last_success_at_ms = previous.last_success_at_ms;
                if previous.schedule.map(Schedule::spec) == schedule {
                    profile.schedule = previous.schedule;
                }
            }
            *previous = profile;
        } else {
            profile.id = self.next_profile_id;
            self.next_profile_id = self
                .next_profile_id
                .checked_add(1)
                .ok_or("Profile ID limit reached.")?;
            self.profiles.push(profile);
        }
        Ok(())
    }

    pub fn has_due(&self, now: i64) -> bool {
        self.running.is_some()
            || self
                .profiles
                .iter()
                .any(|p| p.schedule.is_some_and(|s| s.enabled && s.next_at_ms <= now))
    }

    pub fn claim(&mut self, manual: Option<u64>, now: i64, opened: i64) -> Result<Option<Profile>> {
        // The caller holds the inventory lock, so an existing durable running
        // record cannot belong to a live instance.
        if let Some(previous) = self.running.take() {
            let schedule = self.profile_mut(previous.profile_id)?.schedule.as_mut();
            let paused = schedule.is_some_and(|schedule| std::mem::take(&mut schedule.enabled));
            self.event(Event {
                profile_id: previous.profile_id,
                at_ms: now,
                scheduled: previous.scheduled,
                status: Status::Interrupted,
                detail: Some(if paused {
                    "The app closed before this run completed. Review the scope and resume its schedule when ready."
                } else {
                    "The app closed before this run completed."
                }.into()),
                logical_bytes: None,
                history_id: None,
            });
            if manual.is_none() {
                return Ok(None);
            }
        }
        let id = if let Some(id) = manual {
            self.profile(id)?;
            Some(id)
        } else {
            let mut next = None;
            let mut missed = Vec::new();
            for profile in &mut self.profiles {
                let Some(schedule) = profile
                    .schedule
                    .as_mut()
                    .filter(|schedule| schedule.enabled)
                else {
                    continue;
                };
                let due = schedule.next_at_ms;
                match arrival(due, now, opened) {
                    Arrival::Pending => (),
                    Arrival::Missed => {
                        schedule.next_at_ms = schedule.cadence.next_after(due, now);
                        missed.push(profile.id);
                    }
                    Arrival::Due if next.is_none_or(|key| (due, profile.id) < key) => {
                        next = Some((due, profile.id))
                    }
                    Arrival::Due => (),
                }
            }
            for id in missed {
                self.event(Event {
                    profile_id: id,
                    at_ms: now,
                    scheduled: true,
                    status: Status::Missed,
                    detail: Some(
                        "The planned start window passed. The next occurrence remains scheduled."
                            .into(),
                    ),
                    logical_bytes: None,
                    history_id: None,
                });
            }
            next.map(|(_, id)| id)
        };
        let Some(id) = id else { return Ok(None) };
        if manual.is_none() {
            if let Some(schedule) = &mut self.profile_mut(id)?.schedule {
                schedule.next_at_ms = schedule.cadence.next_after(schedule.next_at_ms, now);
            }
        }
        self.running = Some(Running {
            profile_id: id,
            since_ms: now,
            scheduled: manual.is_none(),
        });
        Ok(Some(self.profile(id)?.clone()))
    }

    pub fn event(&mut self, event: Event) {
        self.events.insert(0, event);
        self.events.truncate(MAX_EVENTS);
    }

    pub fn set_alert_preferences(&mut self, prefs: AlertPrefs, now: i64) {
        if self.alert_prefs == prefs {
            return;
        }
        self.alert_prefs = prefs;
        self.next_check_at_ms = now;
        self.monitor_notice = None;
        self.alerts
            .iter_mut()
            .filter(|a| !prefs.enabled(a.kind))
            .for_each(|a| a.active = false);
    }

    pub fn alert(&mut self, mut sample: Alert, active: bool) {
        let previous = self
            .alerts
            .iter_mut()
            .find(|a| a.kind == sample.kind && a.subject == sample.subject);
        if !active || !self.alert_prefs.enabled(sample.kind) {
            if let Some(previous) = previous {
                previous.active = false;
            }
            return;
        }
        if let Some(previous) = previous {
            if previous.active {
                previous.value = sample.value;
                previous.detail = sample.detail.take();
                previous.history_id = sample.history_id;
                return;
            }
            if sample.at_ms.saturating_sub(previous.at_ms) < self.alert_prefs.cooldown.millis() {
                return;
            }
        }
        self.alerts
            .retain(|a| a.kind != sample.kind || a.subject != sample.subject);
        sample.id = self.next_alert_id;
        self.next_alert_id = self.next_alert_id.saturating_add(1);
        sample.active = true;
        self.alerts.insert(0, sample);
        self.alerts.truncate(MAX_ALERTS);
    }
}
