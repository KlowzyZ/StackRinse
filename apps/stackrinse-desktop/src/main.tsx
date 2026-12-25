import { CandidateList } from "./candidate-list";
import { createRoot } from "react-dom/client";
import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  ArrowLeft,
  ArrowRight,
  ChevronRight,
  ChartNoAxesCombined,
  CalendarClock,
  CircleAlert,
  ClipboardCheck,
  Database,
  FolderOpen,
  History,
  LayoutDashboard,
  Trash2,
  ScanLine,
  Settings2,
  ShieldCheck,
  Square,
  X,
} from "lucide-react";
import "@fontsource-variable/inter";
import "@fontsource/ibm-plex-mono/400.css";
import { version } from "../package.json";
import mark from "../src-tauri/icons/mark.svg";
import "./style.css";
import { Overview, summarizeOverview } from "./overview";
import type { AutomationState, Edit as AutomationEdit } from "./automation";
import { idleAutomation, MonitorSummary } from "./monitor-summary";
import { Explorer, initialExplorer, ProjectDetails, type ChartFilter } from "./projects";
import { ScanLocations, emptySelection } from "./scan-locations";
import { DeveloperStorage, StorageOverview, type StorageKey, type StorageLocation, type StorageReport } from "./developer-storage";
import { ContainerStorage, type ContainerReport } from "./container-storage";
import { DriveOverview, observeFreeSpaceChanges } from "./drive-overview";
import { locationPath, modeName, type Progress, type ScanRequest, type VolumeInventory } from "./scan-model";
import { SavedOverview } from "./saved-overview";
import { useHistoryIndex } from "./history-api";
import { Empty, RiskLabel } from "./shared";
import { binName, CleanupConfirmation } from "./cleanup-confirmation";
import {
  basename,
  bytes,
  initialSettings,
  type Plan,
  type Project,
  type Report,
  type Settings,
} from "./model";

interface CleanOutcome {
  path: string;
  logical_bytes: number;
  skipped?: boolean;
  time?: number;
  method: "trash" | "permanent";
  error?: string | null;
}

const navigation = [
  { name: "Overview", icon: LayoutDashboard },
  { name: "Projects", icon: FolderOpen },
  { name: "Developer Storage", icon: Database },
  { name: "Storage Insights", icon: ChartNoAxesCombined },
  { name: "History", icon: History },
  { name: "Automation", icon: CalendarClock },
  { name: "Cleanup review", icon: ClipboardCheck },
  { name: "Settings", icon: Settings2 },
] as const;
type Screen = (typeof navigation)[number]["name"] | "Project details" | "New scan";
const titles: Record<Screen, string> = {
  Overview: "Storage overview",
  Projects: "Project explorer",
  "Storage Insights": "Storage Insights",
  "Developer Storage": "Developer Storage",
  "Cleanup review": "Cleanup review",
  History: "Scan history",
  Automation: "Automation",
  Settings: "Settings",
  "New scan": "New scan",
  "Project details": "Project details",
};
const subtitles: Partial<Record<Screen, string>> = {
  Overview: "Understand the build artifacts in your workspace.",
  Projects: "Explore projects, artifact sizes, and rebuild costs.",
  "Storage Insights": "See what contributes most, how it changes, and where to investigate.",
  "Developer Storage": "Inspect shared caches, dependency stores, and installed development tools.",
  "Cleanup review": "Check the selected paths and choose how to remove them.",
  History: "Browse local snapshots and compare observed artifact sizes.",
  Automation: "Reuse scan scopes, schedule read-only measurements, and review local storage alerts.",
  Settings: "Manage appearance, exclusions, and project protection.",
  "New scan": "Choose the drives or folders to inspect for development artifacts.",
};
const native = "__TAURI_INTERNALS__" in window;
const StorageInsights = lazy(() => import("./storage-insights").then((view) => ({ default: view.StorageInsights })));
const AutomationView = lazy(() => import("./automation").then((view) => ({ default: view.AutomationView })));
const ScanHistory = lazy(() => import("./history").then((view) => ({ default: view.History })));
const Preferences = lazy(() => import("./preferences").then((view) => ({ default: view.Preferences })));

function CleanupLog({ rows, title }: { rows: CleanOutcome[]; title: string }) {
  return <details className="cleanupLog" open={title === "Cleanup results"}>
    <summary>{title} · {rows.length}</summary>
    <p>Open the {binName}, select an item and choose {binName === "Recycle Bin" ? "Restore" : "Put Back or Restore"}. Recycled bytes still occupy disk space. Sizes are logical file lengths.</p>
    <ul>{rows.map((row, i) => <li key={i}>
      <strong>{row.skipped ? "Skipped" : row.error ? "Failed" : row.method === "trash" ? "Recycled" : "Deleted permanently"}</strong>
      <span>{bytes(row.logical_bytes)} {row.time && " · " + new Date(row.time * 1000).toLocaleString()}</span>
      <code>{locationPath(row.path)}</code>{row.error && <span className="historyDanger">{row.error}</span>}
    </li>)}</ul>
  </details>;
}

function App() {
  const history = useHistoryIndex(native);
  const [screen, setScreen] = useState<Screen>("Overview"),
    [detail, setDetail] = useState<Project | null>(null);
  const [settings, setSettings] = useState<Settings>(initialSettings),
    [report, setReport] = useState<Report | null>(null),
    [lastScan, setLastScan] = useState(""),
    [scanPhase, setScanPhase] = useState<"idle" | "scanning">("idle"),
    [cancelling, setCancelling] = useState(false),
    [progress, setProgress] = useState<Progress | null>(null);
  const [selection, setSelection] = useState(emptySelection);
  const [volumes, setVolumes] = useState<VolumeInventory | null>(null);
  const [driveError, setDriveError] = useState("");
  const [elapsed, setElapsed] = useState(0);
  const [scopeLabel, setScopeLabel] = useState("");
  const [containerReport, setContainerReport] = useState<ContainerReport | null>(null);
  const [storageReport, setStorageReport] = useState<StorageReport | null>(null);
  const [storageLocations, setStorageLocations] = useState<StorageLocation[] | null>(null);
  const [storageCatalogError, setStorageCatalogError] = useState("");
  const [storageDrive, setStorageDrive] = useState<string | null>(null);
  const [storageTool, setStorageTool] = useState<{ value: string } | null>(null);
  const [storageStale, setStorageStale] = useState(false);
  const [automation, setAutomation] = useState<AutomationState | null>(null);
  const [automationBusy, setAutomationBusy] = useState(false);
  const [automationError, setAutomationError] = useState("");
  const automationSequence = useRef(0);
  const automationLock = useRef(false);
  const lastPoll = useRef(-Infinity);
  const [focusedArtifact, setFocusedArtifact] = useState<string | null>(null);
  const [historyTarget, setHistoryTarget] = useState<number | null>(null);
  const detailsOrigin = useRef<"Overview" | "Projects" | "Storage Insights">("Projects");
  const scanSetupOrigin = useRef<{ screen: Screen; top: number }>({ screen: "Overview", top: 0 });
  const catalogRefresh = useRef(0);
  const [actionNotice, setActionNotice] = useState("");
  const [explorer, setExplorer] = useState(initialExplorer);
  const [chartFilter, setChartFilter] = useState<ChartFilter | null>(null);
  const [reviewStale, setReviewStale] = useState(false);
  const [error, setError] = useState(""),
    [historyNotice, setHistoryNotice] = useState(""),
    [saving, setSaving] = useState(false),
    [selected, setSelected] = useState<Set<string>>(new Set()),
    [plan, setPlan] = useState<Plan | null>(null),
    [confirmOpener, setConfirmOpener] = useState<HTMLButtonElement | null>(null),
    [cleaning, setCleaning] = useState(false);
  const [permanent, setPermanent] = useState(false);
  const [results, setResults] = useState<CleanOutcome[]>([]);
  const [activity, setActivity] = useState<CleanOutcome[]>([]);
  const [completed, setCompleted] = useState(0);
  const lastRequest = useRef<ScanRequest | null>(null);
  useEffect(() => {
    if (!native || screen !== "History") return;
    let active = true;
    invoke<CleanOutcome[]>("cleanup_activity").then(rows => {
      if (active) setActivity(rows);
    }).catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [screen, cleaning]);
  const reviewPanel = useRef<HTMLElement>(null);
  const restoreReviewFocus = useRef(false);
  const main = useRef<HTMLElement>(null);
  const projectReturn = useRef<{ target?: string; top: number } | null>(null);
  const heading = useRef<HTMLHeadingElement>(null),
    scanLock = useRef(false),
    settingLock = useRef(false);
  const scanning = scanPhase === "scanning";
  const [loadingSettings, setLoadingSettings] = useState(native);
  const [breakdown, setBreakdown] = useState<"category" | "ecosystem">("category");
  const overviewData = useMemo(() => summarizeOverview(report), [report]);
  const [settingsAttempt, setSettingsAttempt] = useState(0);
  const [settingsError, setSettingsError] = useState(false);
  const baseBusy = loadingSettings || settingsError || scanPhase !== "idle" || saving;
  const busy = baseBusy || cleaning;
  const volumeRefresh = useRef(0);
  const previousVolumeReading = useRef<VolumeInventory | null>(null);
  const [freeSpaceChanges, setFreeSpaceChanges] = useState(new Map<string, number>());
  async function loadDrives() {
    if (!native) return;
    const refresh = ++volumeRefresh.current;
    setDriveError("");
    try {
      const inventory = await invoke<VolumeInventory>("list_volumes");
      if (refresh === volumeRefresh.current) {
        setFreeSpaceChanges(observeFreeSpaceChanges(previousVolumeReading.current, inventory));
        previousVolumeReading.current = inventory;
        setVolumes(inventory);
      }
    } catch (e) {
      if (refresh === volumeRefresh.current) setDriveError(String(e));
    }
  }
  useEffect(() => { void loadDrives(); }, []);
  useEffect(() => {
    if (!scanning) return;
    const started = performance.now();
    const interval = setInterval(() => setElapsed(performance.now() - started), 1000);
    return () => clearInterval(interval);
  }, [scanning]);
  useEffect(() => {
    if (!native) return;
    let live = true;
    const automationRequest = automationSequence.current;
    invoke<Settings & { automation?: AutomationState }>("get_settings")
      .then((s) => {
        if (!live) return;
        setSettings(s);
        if (automationRequest === automationSequence.current) setAutomation(s.automation ?? idleAutomation);
        setSettingsError(false);
      })
      .catch(() => {
        if (live) setSettingsError(true);
      })
      .finally(() => {
        if (live) setLoadingSettings(false);
      });
    return () => { live = false; };
  }, [settingsAttempt]);
  useEffect(() => {
    if (!native) return;
    let live = true;
    const registration = listen<Progress>("scan-progress", (e) => {
      if (live && scanLock.current) setProgress(e.payload);
    }).catch((e) => {
      if (live) setError(String(e));
      return () => {};
    });
    return () => {
      live = false;
      void registration.then((f) => f());
    };
  }, []);
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const apply = () => {
      document.documentElement.dataset.theme =
        settings.appearance === "system"
          ? media.matches
            ? "light"
            : "dark"
          : settings.appearance;
    };
    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [settings.appearance]);
  const requireDesktop = () => {
    if (native) return true;
    setError(
      "Open StackRinse in the desktop app to access local folders and preferences.",
    );
    return false;
  };
  const navigate = (s: Screen, restore?: { target?: string; top: number } | null) => {
    setScreen(s);
    if (s === "History") void history.reload();
    if (s === "Automation") void refreshAutomation();
    requestAnimationFrame(() => {
      const target = restore?.target && main.current?.querySelector<HTMLButtonElement>(
        `[data-return-target="${CSS.escape(restore.target)}"]`,
      );
      if (target && target.getClientRects().length && !target.disabled) {
        main.current?.scrollTo(0, restore?.top ?? 0);
        target.focus({ preventScroll: true });
      } else {
        main.current?.scrollTo(0, 0);
        heading.current?.focus({ preventScroll: true });
      }
    });
  };
  const open = (p: Project, source?: HTMLButtonElement) => {
    projectReturn.current = { target: source?.dataset.returnTarget, top: main.current?.scrollTop ?? 0 };
    detailsOrigin.current = screen === "Overview" || screen === "Storage Insights" ? screen : "Projects";
    setFocusedArtifact(null);
    setDetail(p);
    navigate("Project details");
  };
  const backFromProject = () => {
    const previous = projectReturn.current;
    projectReturn.current = null;
    navigate(detailsOrigin.current, previous);
  };
  const startScanSetup = () => {
    if (busy || !requireDesktop()) return;
    scanSetupOrigin.current = { screen, top: main.current?.scrollTop ?? 0 };
    setActionNotice("");
    navigate("New scan");
  };
  const clearInventory = () => {
    setReport(null);
    setLastScan("");
    setHistoryNotice("");
    setSelected(new Set());
    setPlan(null);
    setDetail(null);
    setScreen((current) =>
      current === "Project details" ? "Projects" : current,
    );
  };
  async function update(command: string, args?: Record<string, unknown>) {
    if (scanLock.current || settingLock.current || !requireDesktop()) return false;
    settingLock.current = true;
    setSaving(true);
    setError("");
    try {
      const next = await invoke<Settings>(command, args);
      setSettings(next);
      const scopeChanged = (
        ["excludedNames", "excludedPaths", "protectedProjects"] as const
      ).some((key) => JSON.stringify(next[key] ?? []) !== JSON.stringify(settings[key] ?? []));
      if (scopeChanged) {
        setPlan(null);
        setSelected(new Set());
        setReviewStale(true);
        setStorageStale(true);
        if (command === "set_preferences") clearInventory();
        else if (report) setActionNotice("Preferences saved. Scan again to update the inventory and review eligibility.");
      }
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      settingLock.current = false;
      setSaving(false);
    }
  }
  async function loadStorageCatalog() {
    if (!native) {
      setStorageCatalogError("Open the desktop app to check locations on this device.");
      return;
    }
    const request = ++catalogRefresh.current;
    setStorageCatalogError("");
    try {
      const locations = await invoke<StorageLocation[]>("storage_catalog");
      if (request === catalogRefresh.current) setStorageLocations(locations);
    } catch (error) {
      if (request === catalogRefresh.current) setStorageCatalogError(String(error));
    }
  }
  function openStorage(drive: string | null = null, tool?: string) {
    setStorageTool(tool ? { value: tool } : null);
    setStorageDrive(drive);
    navigate("Developer Storage");
    if (!storageLocations) void loadStorageCatalog();
  }
  const refreshAutomation = useCallback(async () => {
    if (!native || automationLock.current) return;
    const request = ++automationSequence.current;
    try {
      const result = await invoke<AutomationState>("automation_state");
      if (request === automationSequence.current) setAutomation(result);
    } catch (error) {
      if (request === automationSequence.current) setAutomationError(String(error));
    }
  }, []);

  useEffect(() => {
    window.addEventListener("focus", refreshAutomation);
    return () => window.removeEventListener("focus", refreshAutomation);
  }, [refreshAutomation]);

  async function editAutomation(edit: AutomationEdit) {
    if (!native || automationLock.current || scanLock.current || settingLock.current) return false;
    automationLock.current = true;
    automationSequence.current++;
    setAutomationBusy(true);
    setAutomationError("");
    try {
      setAutomation(await invoke<AutomationState>("automation_edit", { edit }));
      return true;
    } catch (error) {
      setAutomationError(String(error));
      return false;
    } finally {
      automationLock.current = false;
      setAutomationBusy(false);
    }
  }

  const runAutomation = useCallback(async (profileId: number | null, scansLocations: boolean) => {
    if (!native || automationLock.current || scanLock.current || settingLock.current) return;
    automationLock.current = true;
    automationSequence.current++;
    setAutomationBusy(true);
    setAutomationError("");
    if (profileId === null) lastPoll.current = performance.now();
    if (scansLocations) {
      scanLock.current = true;
      setProgress(null);
      setElapsed(0);
      setCancelling(false);
      setScopeLabel("Profile locations");
      setScanPhase("scanning");
    }
    try {
      setAutomation(await invoke<AutomationState>("automation_run", { profileId }));
      if (scansLocations) void history.reload();
    } catch (error) {
      setAutomationError(String(error));
    } finally {
      if (scansLocations) {
        scanLock.current = false;
        setScanPhase("idle");
        setCancelling(false);
      }
      automationLock.current = false;
      setAutomationBusy(false);
    }
  }, [history.reload]);

  useEffect(() => {
    if (!native || !automation || busy || automationBusy) return;
    const nextProfile = Math.min(...automation.profiles.flatMap((profile) =>
      profile.schedule?.enabled ? [profile.schedule.nextAtMs] : []
    ));
    const periodic = automation.alertPrefs.freeSpace;
    const next = Math.min(automation.running ? 0 : nextProfile, periodic ? automation.nextCheckAtMs : Infinity);
    if (!Number.isFinite(next)) return;
    let timer: ReturnType<typeof setTimeout>;
    let live = true;
    function check() {
      if (!live) return;
      const until = Math.max(next - Date.now(), 15_000 - (performance.now() - lastPoll.current));
      if (until > 0) {
        timer = setTimeout(check, Math.min(until, 60_000));
      } else {
        void runAutomation(null, nextProfile <= Date.now() || !!automation?.running);
      }
    }
    timer = setTimeout(check, Math.min(Math.max(0, next - Date.now()), 60_000));
    return () => { live = false; clearTimeout(timer); };
  }, [automation, automationBusy, busy, runAutomation]);

  async function scanContainers() {
    if (scanLock.current || settingLock.current || !requireDesktop()) return;
    scanLock.current = true;
    setContainerReport(null);
    setError("");
    setProgress(null);
    setElapsed(0);
    setCancelling(false);
    setScopeLabel("Container storage");
    setScanPhase("scanning");
    try {
      setContainerReport(await invoke<ContainerReport>("measure_containers"));
    } catch (error) {
      setError(String(error));
    } finally {
      scanLock.current = false;
      setScanPhase("idle");
      setCancelling(false);
    }
  }
  async function scanStorage(selected: StorageKey[], remember: boolean) {
    if (scanLock.current || settingLock.current || !requireDesktop()) return;
    scanLock.current = true;
    setError("");
    setProgress(null);
    setElapsed(0);
    setCancelling(false);
    setScopeLabel("Developer storage");
    setScanPhase("scanning");
    try {
      const result = await invoke<StorageReport>("scan_developer_storage", { selected, remember });
      setStorageReport(result);
      setStorageStale(false);
      if (remember && !result.cancelled) void history.reload();
      void loadDrives();
    } catch (error) {
      setStorageReport(null);
      setError(String(error));
    } finally {
      scanLock.current = false;
      setScanPhase("idle");
      setCancelling(false);
    }
  }
  async function scan(request: ScanRequest, refreshing = false) {
    if (scanLock.current || settingLock.current || !requireDesktop()) return;
    scanLock.current = true;
    setError("");
    setProgress(null);
    setElapsed(0);
    setScopeLabel(modeName[request.kind.mode]);
    if (!refreshing) setResults([]);
    setCancelling(false);
    setActionNotice("");
    try {
      setPlan(null);
      setSelected(new Set());
      setHistoryNotice("");
      setScanPhase("scanning");
      const result = await invoke<Report>("scan", { request });
      lastRequest.current = request;
      setReport(result);
      setReviewStale(false);
      if (result.recentScans) {
        const recentScans = result.recentScans;
        setSettings((current) => ({ ...current, recentScans }));
      }
      setHistoryNotice(result.historyNotice || "");
      setLastScan(
        new Date(result.completedAtMs ?? Date.now()).toLocaleTimeString(undefined, {
          hour: "2-digit",
          minute: "2-digit",
        }),
      );
      if (refreshing) {
        setDetail(null);
        navigate("Cleanup review");
      } else if (request.kind.mode === "project" && result.projects.length === 1) {
        setDetail(result.projects[0]!);
        navigate("Project details");
      } else {
        setDetail(null);
        navigate("Overview");
      }
      if (!result.cancelled && request.kind.mode !== "project") void history.reload();
      void loadDrives();
    } catch (e) {
      clearInventory();
      setError(String(e));
    } finally {
      scanLock.current = false;
      setScanPhase("idle");
      setCancelling(false);
    }
  }
  async function cancel() {
    setCancelling(true);
    try {
      const accepted = await invoke<boolean>("cancel_scan");
      if (!accepted) setCancelling(false);
    } catch (e) {
      setError(String(e));
      setCancelling(false);
    }
  }
  function toggle(path: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
    setPlan(null);
  }
  async function preview(paths: Set<string>) {
    if (!native || settingLock.current || scanLock.current || reviewStale) return;
    if (!paths.size) {
      setPlan(null);
      return;
    }
    settingLock.current = true;
    setSaving(true);
    setError("");
    try {
      const result = await invoke<Plan>("dry_run", { paths: [...paths] });
      setPlan(result);
      if (result.candidates.length !== paths.size) {
        setSelected(
          new Set(result.candidates.map((candidate) => candidate.path)),
        );
        setError(
          "The current protection settings exclude part of your selection. Scan again to refresh the inventory.",
        );
      }
    } catch (e) {
      setPlan(null);
      setError(String(e));
    } finally {
      settingLock.current = false;
      setSaving(false);
    }
  }
  async function clean() {
    if (!native || !plan?.candidates.length || settingLock.current || scanLock.current || reviewStale) return;
    const paths = plan.candidates.map((candidate) => candidate.path);
    settingLock.current = true;
    setCleaning(true);
    setConfirmOpener(null);
    setCompleted(0);
    setCancelling(false);
    setResults([]);
    setError("");
    let unlisten: (() => void) | undefined;
    let outcomes: CleanOutcome[];
    try {
      unlisten = await listen<CleanOutcome>("clean-progress", () => setCompleted(n => n + 1));
      outcomes = await invoke<CleanOutcome[]>("clean", { paths, method: permanent ? "permanent" : "trash" });
      setResults(outcomes);
      setPlan(null);
      setSelected(new Set());
      setReviewStale(true);
    } catch (e) {
      setError(String(e));
      return;
    } finally {
      unlisten?.();
      settingLock.current = false;
      setCleaning(false);
      setCancelling(false);
    }
    const request = lastRequest.current;
    if (request) await scan(request.kind.mode === "project"
      ? { ...request, kind: { mode: "folders" }, remember: false } : request, true);
    const done = outcomes.filter(row => !row.error);
    const skipped = outcomes.filter(row => row.skipped).length;
    const total = bytes(done.reduce((sum, row) => sum + row.logical_bytes, 0));
    const count = done.length + (done.length === 1 ? " item" : " items");
    setActionNotice((permanent ? 'Permanently deleted ' + count + ' (' + total + ' logical).' :
      'Moved ' + count + ' (' + total + ') to the ' + binName + '.') +
      (done.length === outcomes.length ? "" : ' Skipped ' + skipped + ' · Failed ' + (outcomes.length - done.length - skipped)));
  }
  function review() {
    navigate("Cleanup review");
    void preview(selected);
  }
  function reviseReview(next: Set<string>) {
    if (settingLock.current || scanLock.current) return;
    restoreReviewFocus.current = true;
    setSelected(next);
    void preview(next);
  }
  function removeFromReview(path: string) {
    const next = new Set(selected);
    next.delete(path);
    reviseReview(next);
  }
  useEffect(() => {
    if (!restoreReviewFocus.current || saving) return;
    restoreReviewFocus.current = false;
    if (
      screen === "Cleanup review" &&
      document.activeElement === document.body
    ) {
      reviewPanel.current
        ?.querySelector<HTMLButtonElement>(
          ".reviewActions button, .reviewFoot .linkBtn",
        )
        ?.focus();
    }
  }, [plan, saving, screen]);
  const change = (s: Screen) => {
    if (s === "Cleanup review") review();
    else if (s === "Developer Storage") openStorage();
    else navigate(s);
  };
  const active = screen === "Project details" ? detailsOrigin.current : screen;
  const scanAction = (
    <button className="primary" data-return-target="new-scan" disabled={busy} onClick={startScanSetup}>
      <ScanLine size={17} /> New scan
    </button>
  );
  const displayPath = useCallback((path: string) => locationPath(path, report?.scope), [report?.scope]);
  async function folderAction(path: string, action: "open" | "copy") {
    if (!requireDesktop()) return;
    try {
      if (action === "open") await invoke("open_folder", {
        path: displayPath(path),
        volume: report?.scope?.kind && "volumes" in report.scope.kind
          ? report.scope.kind.volumes.find((volume) => displayPath(path).startsWith(volume.root))
          : undefined,
      });
      else {
        await navigator.clipboard.writeText(displayPath(path));
        setActionNotice("Path copied.");
      }
    } catch (e) {
      setError(String(e));
    }
  }
  const explore = (filter: ChartFilter | null = null) => {
    setChartFilter(filter);
    navigate("Projects");
  };
  const driveOverview = volumes?.supported
    ? <DriveOverview inventory={volumes} changes={freeSpaceChanges} report={report} explore={explore} openStorage={openStorage} /> : null;
  return (
    <div className="shell">
      <a className="skipLink" href="#main-content" onClick={(event) => {
        event.preventDefault();
        heading.current?.focus();
      }}>Skip to content</a>
      <aside>
        <div className="brand">
          <img src={mark} alt="" />
          <span>StackRinse<small>by KLOWZY</small></span>
        </div>
        <nav aria-label="Workspace">
          {navigation.filter(({ name }) => name !== "Settings").map(({ name, icon: Icon }) => (
            <button
              key={name}
              title={name}
              aria-label={name}
              aria-current={active === name ? "page" : undefined}
              className={name === "History" || name === "Cleanup review" ? "navBreak" : undefined}
              onClick={() => change(name)}
            >
              <Icon />
              <span>{name}</span>
              {name === "Cleanup review" && !!selected.size && (
                <small aria-hidden="true">{selected.size}</small>
              )}
            </button>
          ))}
        </nav>
        <div className="railBottom">
          <nav aria-label="Preferences">
            <button
              title="Settings"
              aria-label="Settings"
              aria-current={active === "Settings" ? "page" : undefined}
              onClick={() => change("Settings")}
            >
              <Settings2 />
              <span>Settings</span>
            </button>
          </nav>
        </div>
      </aside>
      <div className="workbench">
        <header className="topbar">
          <div>
            <span>Workspace</span>
            <ChevronRight size={12} />
            <b>{active}</b>
          </div>
          <span className="local">
            <ShieldCheck size={14} />
            Local · Offline
          </span>
        </header>
        <main id="main-content" ref={main}>
          <div className="canvas">
            <div className="pageHead">
              <div>
                {screen === "Project details" && (
                  <button
                    className="linkBtn back"
                    onClick={backFromProject}
                  >
                    <ArrowLeft size={14} />
                    Back to {detailsOrigin.current}
                  </button>
                )}
                {screen === "New scan" && !scanning && (
                  <button className="linkBtn back" onClick={() => {
                    const origin = scanSetupOrigin.current;
                    navigate(origin.screen, { target: "new-scan", top: origin.top });
                  }}><ArrowLeft size={14} /> Back to {scanSetupOrigin.current.screen}</button>
                )}
                <h1 tabIndex={-1} ref={heading}>
                  {screen === "Project details" ? detail?.name : titles[screen]}
                </h1>
                {(screen !== "Overview" || report) && (
                  <p>{screen === "Project details" ? detail ? displayPath(detail.path) : "" : subtitles[screen]}</p>
                )}
              </div>
              {scanning ? (
                <button disabled={cancelling} onClick={() => void cancel()}>
                  <Square size={14} />
                  {cancelling ? "Cancelling…" : "Cancel scan"}
                </button>
              ) : (screen !== "New scan" && (screen !== "Overview" || report)) && scanAction}
            </div>
            {settingsError && (
              <div className="alert settingsFailure" role="alert">
                <CircleAlert size={16} aria-hidden="true" />
                <span>StackRinse couldn’t load local settings. Retry before starting a scan or changing preferences.</span>
                <button disabled={loadingSettings} onClick={() => {
                  setLoadingSettings(true);
                  setSettingsAttempt((attempt) => attempt + 1);
                }}>{loadingSettings ? "Retrying…" : "Retry settings"}</button>
              </div>
            )}
            {error && (
              <div className="alert" role="alert">
                <CircleAlert size={16} />
                <span>{error}</span>
                <button aria-label="Dismiss error" onClick={() => setError("")}>
                  <X size={14} />
                </button>
              </div>
            )}
            {actionNotice && (
              <div className="alert" role="status">
                <span>{actionNotice}</span>
                <button aria-label="Dismiss notice" onClick={() => setActionNotice("")}><X size={14} /></button>
              </div>
            )}
            {cleaning && <section className="scanStatus" aria-label="Cleanup progress">
              <strong role="status">{cancelling ? "Stopping after the current item…" : "Checking and cleaning…"} {completed} of {selected.size}</strong>
              <progress value={completed} max={selected.size || 1} />
              <button onClick={() => void cancel()} disabled={cancelling}>Cancel cleanup</button>
            </section>}
            {scanning && (
              <section className="scanStatus liveScan" aria-label="Live scan progress">
                <strong role="status"><Activity size={16} aria-hidden="true" /> {cancelling ? "Cancellation requested" : "Scanning " + scopeLabel.toLowerCase()}</strong>
                <p>{cancelling ? (scopeLabel === "Container storage" ? "Waiting for the Docker request to stop." : "Waiting for the current filesystem operation to return.") : progress?.activeRoot || (scopeLabel === "Container storage" ? "Requesting storage usage from the local Docker Engine…" : "Checking selected locations…")}</p>
                <div className="scanPulse" role="progressbar" aria-label="Scan in progress"><span /></div>
                <p className="mono" title={progress?.activeDirectory}>{progress?.activeDirectory}</p>
                <dl>
                  {[
                    ["Elapsed", Math.floor(Math.max(elapsed, progress?.elapsedMs ?? 0) / 1000) + " s"],
                    ...(scopeLabel === "Container storage" ? [] : [
                    ["Directories", progress?.directories ?? 0],
                    ...(scopeLabel === "Developer storage"
                      ? [["Locations measured", progress?.candidates ?? 0]]
                      : [["Projects", progress?.projects ?? 0], ["Candidates", progress?.candidates ?? 0]]),
                    ["Observed logical size", bytes(progress?.logicalBytes ?? 0)],
                    ["Skipped", progress?.skipped ?? 0],
                    [scopeLabel === "Developer storage" ? "Unreadable entries" : "Warnings shown", progress?.warnings ?? 0],
                    ]),
                  ].map(([label, value]) => <div key={label}><dt>{label}</dt><dd>{value?.toLocaleString()}</dd></div>)}
                </dl>
              </section>
            )}
            {screen === "New scan" && !scanning && (
              <ScanLocations
                settings={settings}
                selection={selection}
                setSelection={setSelection}
                inventory={volumes}
                driveError={driveError}
                refreshDrives={() => void loadDrives()}
                native={native}
                busy={busy}
                start={(request) => void scan(request)}
                update={update}
                openFolder={(path) => void folderAction(path, "open")}
                error={setError}
              />
            )}
            {historyNotice && !scanning && screen === "Overview" && (
              <div className="alert" role="status">
                <CircleAlert size={16} />
                <span>{historyNotice}</span>
                <button aria-label="Dismiss history notice" onClick={() => setHistoryNotice("")}><X size={14} /></button>
              </div>
            )}
            {report?.cancelled && !scanning && (
              <div className="alert" role="status">
                <CircleAlert size={16} />
                Scan cancelled. Run a complete scan before selecting candidates.
              </div>
            )}
            {screen === "Overview" && (
                <Overview
                  report={report}
                  data={overviewData}
                  breakdown={breakdown}
                  setBreakdown={setBreakdown}
                  scanning={scanning}
                  scanAction={scanAction}
                  roots={report?.scope?.roots.length ?? 0}
                  open={open}
                  explore={explore}
                  driveOverview={driveOverview}
                  openDeveloperStorage={() => openStorage()}
                  insightsLink={<section className="panel overviewInsightLink"><div><ChartNoAxesCombined size={19} /><span><strong>Storage Insights</strong><small>See concentrations, compatible changes, and where to investigate.</small></span></div><button className="linkBtn" onClick={() => navigate("Storage Insights")}>Explore insights <ArrowRight size={14} /></button></section>}
                  automationLink={automation && <MonitorSummary state={automation} open={() => navigate("Automation")} />}
                  storageOverview={(report || storageReport) && <StorageOverview report={storageReport} open={() => openStorage()} />}
                  lastScan={lastScan}
                  busy={busy}
                  savedScan={history.index && !history.error ? (
                    <SavedOverview entries={history.index.entries.filter((entry) => entry.domain !== "developer_storage")} open={() => navigate("History")} />
                  ) : null}
                />
            )}
            {(screen === "Developer Storage" || storageLocations !== null) && <div hidden={screen !== "Developer Storage"}><DeveloperStorage
              locations={storageLocations}
              report={storageReport}
              busy={busy}
              catalogError={storageCatalogError}
              refresh={() => void loadStorageCatalog()}
              start={(selected, remember) => void scanStorage(selected, remember)}
              filterDrive={storageDrive}
              focusTool={storageTool}
              openContainers={() => {
                const target = document.getElementById("container-storage-title");
                target?.focus({ preventScroll: true });
                target?.scrollIntoView({ block: "start" });
              }}
            /></div>}
            {screen === "Developer Storage" && <ContainerStorage
              report={containerReport} busy={busy} supported={native && /Linux/i.test(navigator.userAgent)}
              start={() => void scanContainers()}
            />}
            <Suspense fallback={<p className="routeLoading" role="status">Loading {titles[screen].toLowerCase()}…</p>}>
            {screen === "Storage Insights" && <StorageInsights
              project={report?.insights}
              shared={storageReport?.insights}
              projectStale={reviewStale}
              sharedStale={storageStale}
              entries={history.index?.entries ?? []}
              startProjectScan={startScanSetup}
              openShared={(tool) => openStorage(null, tool)}
              openHistory={(id) => { setHistoryTarget(id ?? null); navigate("History"); }}
              hasProject={(path) => !!report?.projects.some((project) => project.path === path)}
              openProject={(path, artifact, source) => {
                const current = report?.projects.find((project) => project.path === path);
                if (!current) return;
                open(current, source);
                setFocusedArtifact(artifact ?? null);
              }}
              explore={(field, value) => explore({ field, value })}
            />}
            {screen === "Automation" && <AutomationView
              state={automation}
              workspaces={settings.workspaces ?? []}
              volumes={volumes}
              busy={busy || automationBusy}
              error={native ? automationError : "Open the desktop app to manage local automation."}
              edit={editAutomation}
              run={(id) => void runAutomation(id, true)}
              history={(id) => { setHistoryTarget(id); navigate("History"); }}
              openEvidence={(kind, id) => {
                if (kind === "free_space") {
                  void loadDrives();
                  navigate("Overview");
                  requestAnimationFrame(() => document.querySelector(".driveOverview")?.scrollIntoView());
                } else if (kind === "failure") document.getElementById("runs-heading")?.scrollIntoView();
                else { setHistoryTarget(id); navigate("History"); }
              }}
            />}
            {screen === "Projects" && <div className="projectStorageLink">
              <button className="linkBtn" onClick={() => openStorage()}>Browse shared developer storage <ArrowRight size={14} /></button>
            </div>}
            {screen === "Projects" && (
                <Explorer
                  projects={report?.projects || []}
                  scanned={!!report}
                  locked={busy || reviewStale || !!report?.cancelled}
                  selectSafe={paths => {
                    const next = new Set(paths);
                    setSelected(next);
                    navigate("Cleanup review");
                    void preview(next);
                  }}
                  open={open}
                  state={explorer}
                  setState={setExplorer}
                  chartFilter={chartFilter}
                  clearChart={() => setChartFilter(null)}
                  displayPath={displayPath}
                />
            )}
            {screen === "Project details" && detail && (
              <ProjectDetails
                p={detail}
                observedAt={report?.completedAtMs}
                focusedArtifact={focusedArtifact}
                preference={settings.protectedProjects.includes(detail.path)}
                protect={() =>
                  void update("set_project_protection", {
                    path: detail.path,
                    protected: !settings.protectedProjects.includes(
                      detail.path,
                    ),
                  })
                }
                locked={busy || !!report?.cancelled}
                reviewLocked={reviewStale}
                displayPath={displayPath}
                openFolder={(path) => void folderAction(path, "open")}
                copyPath={(path) => void folderAction(path, "copy")}
                exclude={(path) => void update("exclude_location", { path })}
                rescan={() => void scan({ roots: [detail.path], kind: { mode: "project" } })}
                selected={selected}
                toggle={toggle}
                review={() => void review()}
              />
            )}
            {screen === "Cleanup review" && (
              <section className="panel" ref={reviewPanel}>
                <header className="sectionHead">
                  <div>
                    <ClipboardCheck />
                    Cleanup review
                  </div>
                  <span className="pill">
                    <Trash2 size={12} />
                    Default · {binName}
                  </span>
                </header>
                {!!results.length && !plan && <CleanupLog rows={results} title="Cleanup results" />}
                {saving && !plan ? (
                  <div role="status" className="prefHint">
                    Preparing preview…
                  </div>
                ) : plan?.candidates.length ? (
                  <>
                    <div
                      className="planTotal"
                      aria-live="polite"
                      aria-atomic="true"
                    >
                      <div>
                        <span className="eyelabel">Selected logical size</span>
                        <strong>{bytes(plan.logical_bytes)}</strong>
                      </div>
                      <span>
                        {plan.candidates.length}{" "}
                        {plan.candidates.length === 1
                          ? "candidate"
                          : "candidates"}
                      </span>
                      <button className="linkBtn" disabled={busy} onClick={() => reviseReview(new Set())}>
                        Clear review selection
                      </button>
                    </div>
                    <dl className="reviewEffects" aria-label="Operation and storage effects">
                      <div><dt>Effect on files</dt><dd>The {binName} allows restoration. Permanent deletion is available for Safe items only.</dd></div>
                      <div><dt>Storage</dt><dd>Recycling moves files without reclaiming their space. Logical size can differ from actual free space.</dd></div>
                    </dl>
                    {plan.complete_inventory === false && <p className="prefHint">
                      This inventory is incomplete. The preview shows only candidates eligible for review.
                    </p>}
                    <CandidateList candidates={plan.candidates}>
                      {(c) => (
                        <article className="candidate" key={c.path}>
                          <div className="candidateTitle">
                            <div className="rowIdentity">
                              <strong>{basename(c.path)}</strong>
                              <small>{displayPath(c.path)}</small>
                            </div>
                            <b className="number">{bytes(c.logical_bytes)}</b>
                          </div>
                          <div className="reviewActions">
                            <RiskLabel risk={c.classification} />
                            <button
                              className="linkBtn"
                              disabled={busy}
                              onClick={() => removeFromReview(c.path)}
                              aria-label={"Remove from review: " + c.path}
                            >
                              <X size={13} />
                              Remove from review
                            </button>
                          </div>
                          <p><b>Review evidence</b> {c.evidence && !c.reason.includes(c.evidence) ? `${c.evidence}. ` : ""}{c.reason}</p>
                          <p>
                            <b>Rebuild</b> {c.rebuild}
                          </p>
                        </article>
                      )}
                    </CandidateList>
                    <p className="prefHint">
                      This review uses the latest scan. Each item is checked
                      again on disk before cleanup.
                    </p>
                  </>
                ) : (
                  <Empty
                    Icon={ClipboardCheck}
                    title={
                      selected.size
                        ? "No eligible candidates"
                        : "Your review is empty"
                    }
                  >
                    Select a candidate in a project to preview its cleanup plan.
                  </Empty>
                )}
                {!!plan?.refusals?.length && <details className="historyDisclosure reviewRefusals">
                  <summary>{plan.refusals.length} {plan.refusals.length === 1 ? "path was" : "paths were"} left out of the preview</summary>
                  <ul>{plan.refusals.map(({ path, reason }) => <li key={path}><code>{displayPath(path)}</code><p>{reason}</p></li>)}</ul>
                </details>}
                <footer className="reviewFoot">
                  <button
                    className="linkBtn"
                    onClick={() => navigate("Projects")}
                  >
                    Browse projects <ArrowRight size={14} />
                  </button>
                  <button
                    className="primary"
                    disabled={busy || cleaning || saving || reviewStale || !plan?.candidates.length}
                    onClick={(event) => { setPermanent(false); setConfirmOpener(event.currentTarget); }}
                  >
                    <Trash2 size={14} /> Move to {binName}
                  </button>
                  {!!plan?.candidates.length && plan.candidates.every(c => c.classification === "rebuildable") &&
                    <button className="historyDanger" disabled={busy || reviewStale}
                      onClick={event => { setPermanent(true); setConfirmOpener(event.currentTarget); }}>Delete permanently</button>}
                  {confirmOpener && plan?.candidates.length ? (
                    <CleanupConfirmation
                      items={plan.candidates}
                      displayPath={displayPath}
                      permanent={permanent}
                      opener={confirmOpener}
                      disabled={cleaning}
                      cancel={() => setConfirmOpener(null)}
                      confirm={() => void clean()}
                    />
                  ) : null}
                </footer>
              </section>
            )}
            {screen === "History" && !!activity.length && <section className="panel"><CleanupLog rows={activity} title="Cleanup activity" /></section>}
            {screen === "History" && (
              <ScanHistory {...history} native={native} busy={busy} initialId={historyTarget} openOverview={() => navigate("Overview")} />
            )}
            {screen === "Settings" && (
              <Preferences
                native={native}
                settings={settings}
                busy={busy}
                removeExclusion={(path) => void update("remove_location_exclusion", { path })}
                openHistory={() => navigate("History")}
                unprotect={(path) =>
                  void update("set_project_protection", {
                    path,
                    protected: false,
                  })
                }
                save={(appearance, excludedNames) =>
                  update("set_preferences", { appearance, excludedNames })
                }
                saveReleaseChannel={(includePrerelease) => update("set_update_channel", { includePrerelease })}
              />
            )}
            </Suspense>
          </div>
        </main>
        <footer className="statusbar">
          <span>
            Clean builds. Keep code.
          </span>
          <span>
            StackRinse {version}
          </span>
        </footer>
      </div>
    </div>
  );
}
const root = createRoot(document.getElementById("root")!);
root.render(<App />);
