import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  ArrowRight, Clock3, Folder, FolderOpen, FolderPlus, HardDrive,
  Layers3, Pencil, Plus, RefreshCw, ScanLine, ShieldCheck, X,
} from "lucide-react";
import { basename, bytes, type Settings } from "./model";
import {
  driveKind, modeName, type Mode, type RecentScan, type ScanRequest,
  type VolumeInventory, type VolumeSelection, type Workspace,
} from "./scan-model";

const modes = [
  { id: "folders", icon: Folder, label: "Scan Folders" },
  { id: "drives", icon: HardDrive, label: "Scan Drives" },
  { id: "all_drives", icon: Layers3, label: "Scan All Drives" },
  { id: "workspaces", icon: FolderOpen, label: "Saved Workspaces" },
] as const;

interface FolderStatus {
  path: string;
  canonical: string | null;
  problem: string | null;
}

export interface LocationSelection {
  mode: Mode;
  folders: string[];
  drives: VolumeSelection[];
  workspaceIds: number[];
  remember: boolean;
}

export const emptySelection: LocationSelection = {
  mode: "folders", folders: [], drives: [], workspaceIds: [], remember: true,
};

export function ScanLocations({
  settings, selection, setSelection, inventory, driveError, refreshDrives,
  native, busy, start, update, openFolder, error,
}: {
  settings: Settings;
  selection: LocationSelection;
  setSelection: (selection: LocationSelection) => void;
  inventory: VolumeInventory | null;
  driveError: string;
  refreshDrives: () => void;
  native: boolean;
  busy: boolean;
  start: (request: ScanRequest) => void;
  update: (command: string, args: Record<string, unknown>) => Promise<boolean>;
  openFolder: (path: string) => void;
  error: (message: string) => void;
}) {
  const { mode, folders, drives, workspaceIds, remember } = selection;
  const [editing, setEditing] = useState<{ id?: number; name: string; folders: string[] } | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [typed, setTyped] = useState("");
  const [picking, setPicking] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [pendingAll, setPendingAll] = useState(false);
  const [validation, setValidation] = useState<{ key: string; rows: FolderStatus[]; error: string } | null>(null);
  const workspaces = settings.workspaces ?? [];
  const chosenWorkspaces = workspaces.filter((w) => workspaceIds.includes(w.id));
  const workspaceFolders = [...new Set(chosenWorkspaces.flatMap((w) => w.folders))];
  const driveMode = mode === "drives" || mode === "all_drives";
  const listedDrives = inventory?.volumes ?? [];
  const eligible = listedDrives.filter((v) => v.selection && (mode !== "all_drives" || v.autoEligible));
  const usableDrives = drives.filter((d) => eligible.some((v) => v.selection?.id === d.id && v.root === d.root));
  const folderList = editing?.folders ?? (mode === "workspaces" ? workspaceFolders : folders);
  const key = JSON.stringify(folderList);
  const checked = validation?.key === key ? validation : null;
  const invalid = checked?.rows.some((row) => !row.canonical) || !!checked?.error;
  const unique = checked?.rows.filter((row) => row.canonical && !row.problem).length ?? 0;
  const locked = busy || picking;
  useEffect(() => {
    if (!pendingAll || !inventory || mode !== "all_drives") return;
    setPendingAll(false);
    setSelection({
      ...selection,
      drives: inventory.volumes.flatMap((v) => v.autoEligible && v.selection ? [v.selection] : []),
    });
  }, [inventory, mode, pendingAll, selection, setSelection]);

  useEffect(() => {
    if (!native || driveMode || key === "[]") return;
    let live = true;
    invoke<FolderStatus[]>("inspect_folders", { paths: JSON.parse(key) })
      .then((rows) => { if (live) setValidation({ key, rows, error: "" }); })
      .catch((e) => { if (live) setValidation({ key, rows: [], error: String(e) }); });
    return () => { live = false; };
  }, [key, native, driveMode]);

  function replaceFolders(next: string[]) {
    if (editing) setEditing({ ...editing, folders: next });
    else setSelection({ ...selection, folders: next });
  }
  function acceptFolders(picked: string[], replace = false) {
    replaceFolders([...new Set([...(replace ? [] : folderList), ...picked])]);
  }
  const onDrop = useRef(acceptFolders);
  onDrop.current = acceptFolders;
  const dropEnabled = native && !locked && (mode === "folders" || editing !== null);
  useEffect(() => {
    if (!dropEnabled) return;
    let live = true;
    const registration = Promise.resolve().then(() => getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (!live) return;
      setDragging(payload.type === "enter" || payload.type === "over");
      if (payload.type === "drop") onDrop.current(payload.paths);
    })).catch(() => () => {});
    return () => { live = false; void registration.then((off) => off()); };
  }, [dropEnabled]);
  async function pick(replace = false) {
    if (!native) return error("Open the desktop application to choose local folders.");
    setPicking(true);
    try {
      const picked = await invoke<string[]>("pick_folders");
      if (picked.length) acceptFolders(picked, replace);
    } catch (e) {
      error(String(e));
    } finally {
      setPicking(false);
    }
  }

  function selectMode(next: Mode) {
    if (next === mode && !editing) return;
    setPendingAll(next === "all_drives" && !inventory);
    setEditing(null);
    setConfirmDelete(false);
    setDragging(false);
    setSelection({
      ...selection,
      mode: next,
      drives: next === "all_drives"
        ? listedDrives.flatMap((v) => v.autoEligible && v.selection ? [v.selection] : [])
        : next === "drives" ? [] : drives,
    });
  }
  function loadRecent(recent: RecentScan) {
    setPendingAll(false);
    setEditing(null);
    const { kind } = recent;
    if (kind.mode === "project") return;
    setSelection({
      ...selection,
      mode: kind.mode,
      folders: kind.mode === "folders" ? recent.roots : folders,
      drives: "volumes" in kind ? kind.volumes : [],
      workspaceIds: kind.mode === "workspaces" ? kind.ids : [],
    });
  }
  function startSelection() {
    if (mode === "folders") start({ roots: folders, kind: { mode }, ...(remember ? {} : { remember: false }) });
    else if (mode === "workspaces") start({ roots: [], kind: { mode, ids: workspaceIds } });
    else start({ roots: [], kind: { mode, volumes: usableDrives } });
  }
  function editWorkspace(workspace?: Workspace) {
    setConfirmDelete(false);
    setEditing(workspace ? { ...workspace } : { name: "", folders: mode === "folders" ? folders : [] });
    setSelection({ ...selection, mode: "workspaces" });
  }
  const count = driveMode ? usableDrives.length : unique;
  const recent = settings.recentScans ?? [];
  const missingWorkspace = mode === "workspaces" && chosenWorkspaces.length !== workspaceIds.length;
  const missingDrive = driveMode && !!inventory && usableDrives.length !== drives.length;
  const canStart = !locked && !editing && !!count && !invalid && !missingDrive && !missingWorkspace;

  function folderRows(editable: boolean) {
    return <>
      {editable && (
        <div className={"locationTools" + (dragging ? " dragging" : "")}>
          <button onClick={() => void pick()} disabled={locked}><FolderPlus size={16} />{picking ? "Choosing folders…" : "Add folders"}</button>
          <form className="pathEntry" onSubmit={event => {
            event.preventDefault();
            const value = typed.trim().replace(/^"(.+)"$/, "$1");
            if (value) { acceptFolders([value]); setTyped(""); }
          }}>
            <input aria-label="Folder path" placeholder="Paste a folder path" value={typed} disabled={locked} onChange={e => setTyped(e.target.value)} />
            <button disabled={locked || !typed.trim()}>Add path</button>
          </form>
          {!!folderList.length && <>
            <button className="linkBtn" disabled={locked} onClick={() => void pick(true)}>Replace selection</button>
            <button className="linkBtn" disabled={locked} onClick={() => replaceFolders([])}>Clear selection</button>
          </>}
        </div>
      )}
      {!folderList.length ? (
        <div className="locationEmpty">
          <FolderOpen size={24} />
          <strong> {editable ? "Choose folders to scan" : "Select a workspace"}</strong>
          <p>{editable ? "Add folders from your computer or drop them here." : "The folders in your selection appear here."}</p>
        </div>
      ) : (
        <ul className="locationList">
          {folderList.map((path) => {
            const found = checked?.rows.find((row) => row.path === path);
            return <li className="locationRow" key={path}>
              <Folder size={18} />
              <div className="locationIdentity">
                <strong>{basename(path) || path}</strong>
                <span className="mono">{path}</span>
                {found?.problem && <span className="locationProblem">{found.problem}</span>}
              </div>
              {found?.canonical && (
                <button className="locationIcon" title="Open folder" aria-label={"Open folder " + path} onClick={() => openFolder(path)}>
                  <FolderOpen size={16} />
                </button>
              )}
              {editable && (
                <button className="locationIcon" title="Remove from selection" aria-label={"Remove folder " + path} disabled={locked} onClick={() => replaceFolders(folderList.filter((item) => item !== path))}>
                  <X size={16} />
                </button>
              )}
            </li>;
          })}
        </ul>
      )}
      {checked?.error && <p className="locationProblem" role="alert">{checked.error}</p>}
    </>;
  }
  return (
    <div className="scanWorkbench">
      <div className="scanModes" role="group" aria-label="Scan mode">
        {modes.map(({ id, label, icon: Icon }) => (
          <button key={id} aria-pressed={mode === id} disabled={locked} onClick={() => selectMode(id)}>
            <Icon size={17} />{label}
          </button>
        ))}
      </div>
      <div className="scanLayout">
        <section className="panel locationPanel" aria-label="Scan locations">
          <header className="sectionHead">
            <div>{driveMode ? <HardDrive /> : <Folder />}{
              mode === "all_drives" ? "Eligible local drives" :
              mode === "drives" ? "Available drives" :
              editing ? (editing.id ? "Edit workspace" : "New workspace") :
              mode === "workspaces" ? "Saved workspaces" : "Selected folders"
            }</div>
            {driveMode && <button className="linkBtn" disabled={locked} onClick={refreshDrives}><RefreshCw size={14} /> Refresh drives</button>}
            {mode === "workspaces" && !editing && <button disabled={locked} onClick={() => editWorkspace()}><Plus size={15} /> New workspace</button>}
          </header>
          {mode === "folders" && folderRows(true)}
          {driveMode && <>
            {!inventory && !driveError && <p className="prefHint" role="status">Reading volume information…</p>}
            {driveError && <p className="prefHint locationProblem" role="alert">{driveError}</p>}
            {inventory && !inventory.supported && <p className="prefHint">Native drive discovery is available on Windows. Use Scan Folders on this platform.</p>}
            {inventory?.supported && !listedDrives.length && <p className="prefHint">No drives were reported by Windows.</p>}
            {mode === "all_drives" && inventory?.supported && (
              <div className="locationTools">
                <p>Fixed local drives only. Uncheck any drive to leave it out.</p>
                <button className="linkBtn" disabled={locked || !eligible.length} onClick={() => setSelection({ ...selection, drives: eligible.flatMap((v) => v.selection ? [v.selection] : []) })}>Select eligible drives</button>
              </div>
            )}
            {!!drives.length && <div className="locationTools"><span>{usableDrives.length} selected</span>
              <button className="linkBtn" disabled={locked} onClick={() => setSelection({ ...selection, drives: [] })}>Clear drives</button></div>}
            <ul className="locationList driveList">
              {listedDrives.map((v) => {
                const chosen = usableDrives.some((item) => item.root === v.root);
                const available = eligible.includes(v);
                const used = v.total !== null && v.free !== null && v.free <= v.total ? v.total - v.free : null;
                return <li className="driveRow" key={v.root}>
                  <label className="driveIdentity">
                    <input type="checkbox" checked={chosen} disabled={locked || !available} onChange={() => {
                      if (!v.selection) return;
                      setSelection({ ...selection, drives: chosen ? drives.filter((item) => item.root !== v.root) : [...drives, v.selection] });
                    }} />
                    <HardDrive size={20} />
                    <span><strong>{v.label || "Local volume"} <code>{v.root}</code></strong>
                      <small>{driveKind[v.kind]}{v.filesystem ? " · " + v.filesystem : ""}</small></span>
                  </label>
                  <div className="driveMeter">
                    {used !== null && v.total !== null && v.total > 0 ? <>
                      <progress aria-label={"Used space on " + v.root} value={used} max={v.total} />
                      <small>{bytes(used)} used of {bytes(v.total)} · {v.available !== null ? bytes(v.available) + " available" : "Availability unknown"}</small>
                    </> : <small>Capacity unavailable</small>}
                  </div>
                  <small className={available ? "driveReady" : ""}>{!available && v.selection ? (v.kind === "fixed" ? "Partition type unverified" : "Excluded by scope") : v.status}</small>
                  {!!v.aliases.length && <small className="driveAliases">Also mounted at {v.aliases.join(", ")}</small>}
                </li>;
              })}
            </ul>
            {missingDrive && <p className="prefHint locationProblem" role="alert">
              A selected drive changed or disconnected. Review the current list.
              {" "}<button className="linkBtn" onClick={() => setSelection({ ...selection, drives: usableDrives })}>Remove unavailable selections</button>
            </p>}
          </>}
          {mode === "workspaces" && (editing ? <>
            <form className="workspaceName" onSubmit={async (e) => {
              e.preventDefault();
              if (await update("edit_workspace", { edit: { action: "save", ...editing } })) setEditing(null);
            }}>
              <label htmlFor="workspace-name">Workspace name</label>
              <input id="workspace-name" value={editing.name} onChange={(e) => setEditing({ ...editing, name: e.target.value })} required maxLength={100} disabled={locked} />
              <button className="primary" disabled={locked || !editing.name.trim() || !!invalid}>Save workspace</button>
              <button type="button" className="linkBtn" onClick={() => setEditing(null)}>Cancel</button>
              {editing.id && <button type="button" className="linkBtn" onClick={() => setConfirmDelete(true)}>Remove workspace</button>}
            </form>
            {confirmDelete && <div className="locationTools">
              <span>Remove this saved workspace?</span>
              <button disabled={locked} onClick={async () => {
                if (await update("edit_workspace", { edit: { action: "remove", id: editing.id } })) {
                  setSelection({ ...selection, workspaceIds: workspaceIds.filter((id) => id !== editing.id) });
                  setEditing(null);
                }
              }}>Remove saved workspace</button>
            </div>}
            {folderRows(true)}
          </> : <>
            <ul className="locationList">
              {workspaces.map((w) => <li className="locationRow" key={w.id}>
                <label className="workspaceChoice">
                  <input type="checkbox" checked={workspaceIds.includes(w.id)} disabled={locked} onChange={() => setSelection({
                    ...selection,
                    workspaceIds: workspaceIds.includes(w.id) ? workspaceIds.filter((id) => id !== w.id) : [...workspaceIds, w.id],
                  })} />
                  <span><strong>{w.name}</strong><small>{w.folders.length} {w.folders.length === 1 ? "folder" : "folders"}</small></span>
                </label>
                <button className="linkBtn" disabled={locked} aria-label={"Select only " + w.name} onClick={() => setSelection({ ...selection, workspaceIds: [w.id] })}><ArrowRight size={14} /> Use workspace</button>
                <button className="locationIcon" disabled={locked} title="Edit workspace" aria-label={"Edit workspace " + w.name} onClick={() => editWorkspace(w)}><Pencil size={15} /></button>
              </li>)}
            </ul>
            {missingWorkspace && <p className="prefHint locationProblem" role="alert">
              A selected workspace was removed.{" "}
              <button className="linkBtn" onClick={() => setSelection({ ...selection, workspaceIds: chosenWorkspaces.map((w) => w.id) })}>Refresh selection</button>
            </p>}
            {!!workspaceFolders.length && <h3 className="workspaceFoldersHeading">Folders in this scan</h3>}
            {folderRows(false)}
          </>)}
        </section>
        <div className="scanSide">
          <section className="panel scopePanel" aria-label="Review scan scope">
            <span className="eyelabel">Scan scope</span>
            <strong>{count} {driveMode ? (count === 1 ? "drive" : "drives") : (count === 1 ? "folder" : "folders")}</strong>
            {driveMode && !!count && <p><code>{usableDrives.map((d) => d.root).join(", ")}</code></p>}
            {!driveMode && !!folderList.length && !checked && <p role="status">Checking selected locations…</p>}
            {invalid && <p className="locationProblem">Remove unavailable locations before scanning.</p>}
            <p><ShieldCheck size={16} /> {driveMode
              ? "Skips protected system locations, links, mounted volumes, and cloud placeholders."
              : mode === "workspaces" ? "Overlapping folders are scanned once."
                : "Folder selection is temporary. Save a workspace to reuse it."}
            </p>
            {mode === "folders" && <label className="rememberScope">
              <input type="checkbox" checked={remember} disabled={locked} onChange={(event) => setSelection({ ...selection, remember: event.target.checked })} />
              Keep in recent locations and history
            </label>}
            <button className="primary" disabled={!canStart} onClick={startSelection}><ScanLine size={17} /> Start scan</button>
            {mode === "folders" && !!count && <button className="linkBtn" disabled={locked || !!invalid} onClick={() => editWorkspace()}>Save selection as workspace</button>}
          </section>
          {!!recent.length && (
            <section className="panel recentPanel" aria-label="Recent scan locations">
              <header className="sectionHead"><div><Clock3 /> Recent locations</div></header>
              {recent.map((item, i) => (
                <button className="recentLocation" disabled={locked} key={i} onClick={() => loadRecent(item)}>
                  <span><strong>{i === 0 ? "Previous scan" : item.label}</strong>
                    <small>{modeName[item.kind.mode]} · {"volumes" in item.kind
                      ? item.kind.volumes.map((v) => v.root).join(", ")
                      : item.roots.length === 1 ? item.roots[0] : item.roots.length + " folders"}</small></span>
                  <ArrowRight size={15} />
                </button>
              ))}
            </section>
          )}
        </div>
      </div>
    </div>
  );
}
