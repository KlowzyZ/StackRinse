import { useEffect, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Activity, ArrowRight, Bell, CalendarClock, CircleAlert, Clock3, Copy, FolderOpen, Pencil, Play, Plus, X } from "lucide-react";
import { bytes } from "./model";
import { formatScanDate } from "./history-api";
import { locationPath, type VolumeInventory, type VolumeSelection, type Workspace } from "./scan-model";
import type { StorageKey, StorageLocation } from "./developer-storage";

export type Scope =
  | { kind: "folders"; roots: string[] }
  | { kind: "workspaces"; ids: number[] }
  | { kind: "drives"; volumes: VolumeSelection[] }
  | { kind: "storage"; locations: StorageKey[] };
type BoundRoot = { path: string; identity: string };
type ScheduleSpec = { cadence: "daily" | "weekly"; enabled: boolean; allowDriveSchedule: boolean };
export type Profile = {
  id: number;
  name: string;
  scope: Scope;
  bindings: BoundRoot[];
  remember: boolean;
  schedule: (ScheduleSpec & { nextAtMs: number }) | null;
  lastSuccessAtMs: number | null;
};
type Status = "complete" | "partial" | "failed" | "unavailable" | "cancelled" | "missed" | "interrupted";
type RunEvent = {
  profileId: number; atMs: number; scheduled: boolean; status: Status;
  detail: string | null; logicalBytes: number | null; historyId: number | null;
};
type AlertKind = "free_space" | "project_growth" | "storage_growth" | "failure" | "recovery";
type Alert = {
  id: number; kind: AlertKind; subject: string; atMs: number; active: boolean; dismissed: boolean;
  value: number | null; detail: string | null; historyId: number | null;
};
export type AlertPreferences = {
  freeSpace: { minimumBytes: number | null; minimumPercent: number | null } | null;
  projectGrowth: number | null; storageGrowth: number | null; failures: boolean; recovery: boolean;
  cooldown: "half_hour" | "two_hours" | "day";
};
export type AutomationState = {
  profiles: Profile[]; events: RunEvent[];
  running: { profileId: number; sinceMs: number; scheduled: boolean } | null;
  alerts: Alert[]; alertPrefs: AlertPreferences; nextCheckAtMs: number; monitorNotice: string | null;
};
export type Edit =
  | { action: "save"; id: number | null; name: string; scope: Scope; remember: boolean; schedule: ScheduleSpec | null; preview: BoundRoot[] }
  | { action: "rename" | "duplicate"; id: number; name: string }
  | { action: "remove" | "pause" | "dismiss"; id: number }
  | { action: "alerts"; preferences: AlertPreferences };

const scopeLabel: Record<Scope["kind"], string> = {
  folders: "Selected folders", workspaces: "Saved workspaces", drives: "Selected fixed drives", storage: "Developer Storage",
};
const runLabel: Record<Status, string> = {
  complete: "Complete", partial: "Incomplete", failed: "Failed", unavailable: "Scope unavailable",
  cancelled: "Cancelled", missed: "Missed", interrupted: "Interrupted",
};
const alertLabel: Record<AlertKind, string> = {
  free_space: "Low available drive space", project_growth: "Project artifact growth",
  storage_growth: "Shared storage growth", failure: "Scheduled scan needs attention", recovery: "Recovery records need attention",
};

function profilePaths(profile: Profile): string[] {
  return profile.scope.kind === "drives" ? profile.scope.volumes.map((volume) => volume.root)
    : profile.bindings.map((binding) => locationPath(binding.path));
}

function MonitorSummary({ state, open }: { state: AutomationState; open: () => void }) {
  const count = state.profiles.filter((profile) => profile.schedule?.enabled).length;
  const alerts = state.alerts.filter((alert) => alert.active && !alert.dismissed).length;
  if (!state.profiles.length && !alerts) return null;
  return <section className="panel overviewInsightLink" aria-label="Automation status">
    <div><Activity size={19} /><span><strong>Automation</strong><small>{count} active {count === 1 ? "schedule" : "schedules"} · {alerts} current {alerts === 1 ? "alert" : "alerts"} · App open only</small></span></div>
    <button className="linkBtn" onClick={open}>Open Automation <ArrowRight size={14}/></button>
  </section>;
}
export { MonitorSummary };

function ProfileEditor({ profile, workspaces, volumes, busy, save, close }: {
  profile: Profile | null;
  workspaces: Workspace[];
  volumes: VolumeInventory | null;
  busy: boolean;
  save: (edit: Edit) => Promise<boolean>;
  close: () => void;
}) {
  const [name, setName] = useState(profile?.name ?? "");
  const [scope, setScope] = useState<Scope>(profile?.scope ?? { kind: "folders", roots: [] });
  const [remember, setRemember] = useState(profile?.remember ?? true);
  const [cadence, setCadence] = useState<ScheduleSpec["cadence"] | "">(profile?.schedule?.cadence ?? "");
  const [enabled, setEnabled] = useState(profile?.schedule?.enabled ?? false);
  const [driveConsent, setDriveConsent] = useState(profile?.schedule?.allowDriveSchedule ?? false);
  const [preview, setPreview] = useState<BoundRoot[] | null>(null);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState("");
  const [catalog, setCatalog] = useState<StorageLocation[] | null>(null);
  const locked = checking || busy;
  const nonempty = Object.values(scope).some((value) => Array.isArray(value) && value.length > 0);
  const selectedDrives = volumes?.volumes.filter((volume) => volume.autoEligible && volume.selection) ?? [];
  useEffect(() => {
    if (scope.kind !== "storage" || catalog) return;
    let live = true;
    invoke<StorageLocation[]>("storage_catalog").then(
      (items) => { if (live) setCatalog(items); },
      (failure) => { if (live) setError(String(failure)); },
    );
    return () => { live = false; };
  }, [scope.kind, catalog]);
  function choose(next: Scope) {
    setScope(next);
    setPreview(null);
    setError("");
    setDriveConsent(false);
  }
  async function folders() {
    setChecking(true);
    try {
      const selected = await invoke<string[]>("pick_folders");
      if (scope.kind === "folders" && selected.length) choose({ kind: "folders", roots: [...new Set([...scope.roots, ...selected])] });
    } catch (failure) {
      setError(String(failure));
    } finally {
      setChecking(false);
    }
  }
  async function check(event: FormEvent) {
    event.preventDefault();
    if (preview) {
      if (await save({
        action: "save", id: profile?.id ?? null, name, scope, remember,
        schedule: cadence ? { cadence, enabled, allowDriveSchedule: driveConsent } : null,
        preview,
      })) close();
      return;
    }
    setChecking(true);
    setError("");
    try {
      setPreview(await invoke<BoundRoot[]>("automation_preview", { scope }));
    } catch (failure) {
      setError(String(failure));
    } finally {
      setChecking(false);
    }
  }
  return <form className="panel automationEditor" onSubmit={(event) => void check(event)} aria-label={profile ? "Edit scan profile" : "New scan profile"}>
    <header className="sectionHead"><div><Pencil /><h2>{profile ? "Edit scan profile" : "New scan profile"}</h2></div>
      <button type="button" className="linkBtn" onClick={close} disabled={locked}><X size={14} /> Close</button></header>
    <div className="automationForm">
      <div className="automationFields">
        <label>Profile name<input autoFocus required maxLength={100} value={name} onChange={(event) => setName(event.target.value)} disabled={locked} /></label>
        <label>Scan source<select value={scope.kind} onChange={(event) => {
          switch (event.target.value) {
            case "workspaces": choose({ kind: "workspaces", ids: [] }); break;
            case "drives": choose({ kind: "drives", volumes: [] }); break;
            case "storage": choose({ kind: "storage", locations: [] }); break;
            default: choose({ kind: "folders", roots: [] });
          }
        }} disabled={locked}>
          {Object.entries(scopeLabel).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
        </select></label>
      </div>
      <fieldset className="profileSources" disabled={locked}>
        <legend>Locations</legend>
        {scope.kind === "folders" && <>
          <button type="button" onClick={() => void folders()}><FolderOpen size={15} /> Add folders</button>
          {scope.roots.map((root) => <div className="profileFolder" key={root}><span>{locationPath(root)}</span>
            <button type="button" className="linkBtn" aria-label={`Remove ${root} from profile`} onClick={() => choose({ kind: "folders", roots: scope.roots.filter((item) => item !== root) })}><X size={14} /></button></div>)}
        </>}
        {scope.kind === "workspaces" && (workspaces.length ? workspaces.map((workspace) => <label className="profileCheck" key={workspace.id}>
          <input type="checkbox" checked={scope.ids.includes(workspace.id)} onChange={(event) => choose({
            kind: "workspaces", ids: event.target.checked ? [...scope.ids, workspace.id] : scope.ids.filter((item) => item !== workspace.id),
          })} /> {workspace.name}
        </label>) : <p>Save a workspace from New scan, or choose Selected folders.</p>)}
        {scope.kind === "drives" && (selectedDrives.length ? selectedDrives.map((drive) => {
          const volume = drive.selection!;
          return <label className="profileCheck" key={volume.id}>
            <input type="checkbox" checked={scope.volumes.some((item) => item.id === volume.id)} onChange={(event) => choose({
              kind: "drives", volumes: event.target.checked ? [...scope.volumes, volume] : scope.volumes.filter((item) => item.id !== volume.id),
            })} /> {drive.root} {drive.label}
          </label>;
        }) : <p>No eligible fixed drives are available. Native drive selection is supported on Windows.</p>)}
        {scope.kind === "storage" && (catalog ? catalog.map((location) => <label className="profileCheck" key={location.id}>
          <input type="checkbox" checked={scope.locations.some((item) => item.id === location.id && item.path === location.path)} onChange={(event) => choose({
            kind: "storage", locations: [...scope.locations.filter((item) => item.id !== location.id), ...(event.target.checked ? [{ id: location.id, path: location.path }] : [])],
          })} /> <span>{location.tool} · {location.label}<small>{locationPath(location.path)}</small></span>
        </label>) : <p role="status">Checking available storage locations…</p>)}
      </fieldset>
      <div className="automationFields">
        <label>Schedule<select value={cadence} onChange={(event) => {
          setCadence(event.target.value as typeof cadence);
          if (!event.target.value) setEnabled(false);
        }} disabled={locked}>
          <option value="">On demand</option><option value="daily">Daily · every 24 hours</option><option value="weekly">Weekly · every 7 days</option>
        </select></label>
        <div className="profileOptions">
          <label className="profileCheck"><input type="checkbox" checked={remember} disabled={locked} onChange={(event) => setRemember(event.target.checked)} /> Save measurements in History</label>
          {cadence && <label className="profileCheck"><input type="checkbox" checked={enabled} disabled={locked} onChange={(event) => setEnabled(event.target.checked)} /> Enable schedule while the app is open</label>}
          {cadence && enabled && scope.kind === "drives" && <label className="profileCheck"><input type="checkbox" checked={driveConsent} disabled={locked} onChange={(event) => setDriveConsent(event.target.checked)} /> Allow recurring scans of these fixed drives</label>}
        </div>
      </div>
      {preview && <div className="profileReview">
        <strong>Exact scope to save</strong>
        <ul>{(scope.kind === "drives" ? scope.volumes.map((volume) => volume.root) : preview.map((root) => locationPath(root.path))).map((path) => <li key={path}>{path}</li>)}</ul>
        <p>Current protection and exclusions apply at run time. A changed location must be reviewed again.</p>
      </div>}
      {error && <p role="alert" className="locationProblem">{error}</p>}
      <div className="automationActions">
        <button className="primary" disabled={locked || !name.trim() || !nonempty || (preview !== null && !!cadence && enabled && scope.kind === "drives" && !driveConsent)}>{checking ? "Verifying…" : preview ? "Save profile" : "Review scope"}</button>
        {profile && !preview && <button type="button" className="linkBtn" disabled={locked || !name.trim() || name.trim() === profile.name} onClick={async () => {
          if (await save({ action: "rename", id: profile.id, name })) close();
        }}>Rename only</button>}
      </div>
    </div>
  </form>;
}

const GIB = 1024 ** 3;
function AlertSettings({ prefs, busy, save }: { prefs: AlertPreferences; busy: boolean; save: (preferences: AlertPreferences) => void }) {
  const field = (bytes: number | null | undefined) => bytes ? String(bytes / GIB) : "";
  const [free, setFree] = useState(field(prefs.freeSpace?.minimumBytes));
  const [percent, setPercent] = useState(prefs.freeSpace?.minimumPercent?.toString() ?? "");
  const [project, setProject] = useState(field(prefs.projectGrowth));
  const [storage, setStorage] = useState(field(prefs.storageGrowth));
  const [failures, setFailures] = useState(prefs.failures);
  const [recovery, setRecovery] = useState(prefs.recovery);
  const [cooldown, setCooldown] = useState(prefs.cooldown);
  const [error, setError] = useState("");
  function submit(event: FormEvent) {
    event.preventDefault();
    const value = (input: string) => input ? Math.round(Number(input) * GIB) : null;
    const sizes = [value(free), value(project), value(storage)] as const;
    const floor = percent ? Number(percent) : null;
    if (sizes.some((size) => size !== null && (!Number.isSafeInteger(size) || size <= 0))
      || (floor !== null && (!Number.isInteger(floor) || floor < 1 || floor > 99))) {
      setError("Enter positive sizes in GiB and a whole percentage from 1 to 99.");
      return;
    }
    setError("");
    save({
      freeSpace: sizes[0] || floor ? { minimumBytes: sizes[0], minimumPercent: floor } : null,
      projectGrowth: sizes[1], storageGrowth: sizes[2], failures, recovery, cooldown,
    });
  }
  return <details className="panel automationPrefs">
    <summary><Bell size={15} /> Alert preferences <ArrowRight size={14}/></summary>
    <form className="automationForm" onSubmit={submit}>
      <p>Alerts appear inside StackRinse. Leave a threshold blank to turn it off. Drive and journal checks run at most every five minutes.</p>
      <fieldset className="automationFields" disabled={busy}>
        <legend>Thresholds</legend>
        <label>Windows available space below (GiB)<input type="number" step="any" min={0} value={free} onChange={(e) => setFree(e.target.value)} placeholder="Off" /></label>
        <label>Windows available space below (%)<input type="number" min={1} max={99} value={percent} onChange={(e) => setPercent(e.target.value)} placeholder="Off" /></label>
        <label>Project growth from compatible history (GiB)<input type="number" step="any" min={0} value={project} onChange={(e) => setProject(e.target.value)} placeholder="Off" /></label>
        <label>Shared storage growth from compatible history (GiB)<input type="number" step="any" min={0} value={storage} onChange={(e) => setStorage(e.target.value)} placeholder="Off" /></label>
        <label className="profileCheck"><input type="checkbox" checked={failures} onChange={(event) => setFailures(event.target.checked)} /> Scheduled scan failures</label>
        <label className="profileCheck"><input type="checkbox" checked={recovery} onChange={(event) => setRecovery(event.target.checked)} /> Recovery records needing attention</label>
        <label>Minimum time before a resolved alert can recur
          <select value={cooldown} onChange={(event) => setCooldown(event.target.value as AlertPreferences["cooldown"])}>
            <option value="half_hour">30 minutes</option>
            <option value="two_hours">2 hours</option>
            <option value="day">24 hours</option>
          </select>
        </label>
      </fieldset>
      {error && <p role="alert">{error}</p>}
      <button className="primary" disabled={busy}>Save alert preferences</button>
    </form>
  </details>;
}

export function AutomationView({ state, workspaces, volumes, busy, error, edit, run, history, openEvidence }: {
  state: AutomationState | null;
  workspaces: Workspace[];
  volumes: VolumeInventory | null;
  busy: boolean;
  error: string;
  edit: (request: Edit) => Promise<boolean>;
  run: (id: number) => void;
  history: (id: number) => void;
  openEvidence: (kind: AlertKind, id: number | null) => void;
}) {
  const [editor, setEditor] = useState<Profile | "new" | null>(null);
  const [removal, setRemoval] = useState<number | null>(null);
  const [showRuns, setShowRuns] = useState(false);
  if (!state) return <p role={error ? "alert" : "status"}>{error || "Loading automation settings…"}</p>;
  const alerts = state.alerts.filter((alert) => alert.active && !alert.dismissed);
  const nameFor = (id: number) => state.profiles.find((profile) => profile.id === id)?.name ?? "Removed profile";
  const enabled = state.profiles.filter((profile) => profile.schedule?.enabled).length;
  return <div className="automationPage">
    <section className="panel automationStatus" aria-label="Monitoring status">
      <div><span className="eyelabel">Monitoring status</span><strong>{enabled || state.alertPrefs.freeSpace || state.alertPrefs.recovery ? "Monitoring while open" : "No background activity"}</strong><p>Schedules and local alerts run in this window. Closing StackRinse stops monitoring.</p></div>
      <button className="primary" onClick={() => setEditor("new")} disabled={busy || editor !== null}><Plus size={16} /> New profile</button>
    </section>
    {error && <p role="alert" className="locationProblem">{error}</p>}
    {state.monitorNotice && <p role="status" className="automationNotice"><CircleAlert size={15} /> {state.monitorNotice}</p>}
    {editor && <ProfileEditor key={editor === "new" ? "new" : editor.id} profile={editor === "new" ? null : editor} workspaces={workspaces} volumes={volumes} busy={busy} save={edit} close={() => setEditor(null)} />}
    <div className="automationColumns">
      <section className="panel automationPanel" aria-labelledby="profile-heading">
        <header className="sectionHead"><div><CalendarClock /><h2 id="profile-heading">Scan profiles</h2></div><span className="eyelabel">{state.profiles.length} saved</span></header>
        {!state.profiles.length && <p className="prefHint">Save a scope here for future runs. Use New scan for ordinary scans.</p>}
        {state.profiles.map((profile) => {
          const active = state.running?.profileId === profile.id;
          const last = state.events.find((event) => event.profileId === profile.id);
          return <article className="profileRow" key={profile.id}>
            <div className="profileTitle"><h3>{profile.name}</h3><small>{active ? "Running" : profile.schedule?.enabled ? "Scheduled" : profile.schedule ? "Paused" : "On demand"}</small></div>
            <p>{scopeLabel[profile.scope.kind]} · {profilePaths(profile).length} {profilePaths(profile).length === 1 ? "location" : "locations"}</p>
            <dl>
              {profile.schedule?.enabled && <div><dt>Next planned</dt><dd>{formatScanDate(profile.schedule.nextAtMs)}</dd></div>}
              <div><dt>Last successful</dt><dd>{profile.lastSuccessAtMs === null ? "No completed scan" : formatScanDate(profile.lastSuccessAtMs)}</dd></div>
              {last && <div><dt>Last attempt</dt><dd>{runLabel[last.status]} · {formatScanDate(last.atMs)}</dd></div>}
            </dl>
            <details><summary>Review exact scope</summary><ul>{profilePaths(profile).map((path) => <li key={path}>{path}</li>)}</ul></details>
            <div className="automationActions">
              <button disabled={busy || active} onClick={() => run(profile.id)}><Play size={14}/> Run now</button>
              {profile.schedule?.enabled && <button className="linkBtn" disabled={busy || active} onClick={() => void edit({ action: "pause", id: profile.id })}>Pause</button>}
              <button className="linkBtn" disabled={busy || active} onClick={() => setEditor(profile)}>{profile.schedule && !profile.schedule.enabled ? "Edit or resume" : "Edit"}</button>
              <button className="linkBtn" disabled={busy} onClick={() => void edit({ action: "duplicate", id: profile.id, name: profile.name.slice(0, 90) + " copy" })}><Copy size={13} /> Duplicate</button>
              <button className="linkBtn" disabled={busy || active} onClick={() => setRemoval(profile.id)}>Remove…</button>
            </div>
            {removal === profile.id && <div className="profileRemove">
              <p>Remove this profile and its run records? Measurements in History are kept.</p>
              <button disabled={busy} onClick={async () => { if (await edit({ action: "remove", id: profile.id })) setRemoval(null); }}>Remove profile</button>
              <button className="linkBtn" onClick={() => setRemoval(null)}>Keep profile</button>
            </div>}
          </article>;
        })}
      </section>
      <div className="automationStack">
        <section className="panel automationPanel" aria-labelledby="alerts-heading">
          <header className="sectionHead"><div><Bell /><h2 id="alerts-heading">Current alerts</h2></div><span className="eyelabel">{alerts.length} active</span></header>
          {!alerts.length && <p className="prefHint">No active alerts to review.</p>}
          {alerts.map((alert) => <article key={alert.id} className="profileRow">
            <h3>{alertLabel[alert.kind]}</h3>
            <p>{alert.subject.startsWith("profile:") ? nameFor(Number(alert.subject.slice(8))) : alert.detail}</p>
            {alert.value !== null && <p className="mono">{alert.kind === "recovery" ? alert.value + " records" : bytes(alert.value)}</p>}
            <div className="automationActions">
              <button className="linkBtn" onClick={() => openEvidence(alert.kind, alert.historyId)}>View evidence <ArrowRight size={14}/></button>
              <button className="linkBtn" disabled={busy} onClick={() => void edit({ action: "dismiss", id: alert.id })}>Dismiss</button>
            </div>
          </article>)}
        </section>
        <AlertSettings key={JSON.stringify(state.alertPrefs)} prefs={state.alertPrefs} busy={busy} save={(preferences) => void edit({ action: "alerts", preferences })} />
      </div>
    </div>
    <section className="panel automationPanel" aria-labelledby="runs-heading">
      <header className="sectionHead"><div><Clock3 /><h2 id="runs-heading">Recent profile runs</h2></div>{state.events.length > 8 && <button className="linkBtn" onClick={() => setShowRuns(!showRuns)}>{showRuns ? "Show fewer" : "Show all"}</button>}</header>
      {!state.events.length && <p className="prefHint">Completed, missed, and failed runs will appear here.</p>}
      <ul className="runEvents">
        {(showRuns ? state.events : state.events.slice(0, 8)).map((event, index) => <li key={`${event.profileId}-${event.atMs}-${index}`}>
          <div><strong>{nameFor(event.profileId)}</strong><small>{formatScanDate(event.atMs)} · {event.scheduled ? "Scheduled" : "Manual"}</small></div>
          <div><strong>{runLabel[event.status]}</strong><small>{event.detail}</small></div>
          <span className="mono">{event.logicalBytes === null ? "" : bytes(event.logicalBytes)}</span>
          {event.historyId !== null && <button className="linkBtn" onClick={() => history(event.historyId!)}>View history <ArrowRight size={14}/></button>}
        </li>)}
      </ul>
    </section>
  </div>;
}
