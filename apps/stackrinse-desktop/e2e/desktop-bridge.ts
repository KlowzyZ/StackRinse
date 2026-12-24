import type { AutomationState, Edit as AutomationEdit, Profile, Scope } from "../src/automation";
import type { ContainerReport } from "../src/container-storage";
import type { Page } from "@playwright/test";
import type { scanFixture } from "./workspace";
import type { HistoryDetail } from "../src/history-api";
import type { StorageLocation, StorageReport } from "../src/developer-storage";
import type { Report } from "../src/model";
import type { ReleaseCheck } from "../src/distribution";
import type { ScanRequest, RecentScan, VolumeInventory, Workspace } from "../src/scan-model";

// Test-only adapter for the Tauri IPC transport. The page receives the actual
// CLI report. The production bundle never imports this module.
export async function connectDesktop(
  page: Page,
  fixture: ReturnType<typeof scanFixture>,
  options: {
    waitForCancel?: boolean;
    rejectPreferences?: boolean;
    settingsError?: () => boolean;
    cancelReady?: () => boolean;
    settings?: { workspaces?: Workspace[]; recentScans?: RecentScan[] };
    volumes?: VolumeInventory | (() => VolumeInventory);
    folders?: string[];
    automation?: AutomationState;
    containerReport?: () => ContainerReport;
    storage?: { catalog: StorageLocation[]; report: StorageReport };
    onScan?: (request: ScanRequest) => void;
    pickFolder?: () => Promise<boolean>;
    scanReport?: () => Report;
    historyError?: () => boolean;
    exportReport?: (args: Record<string, unknown>) => boolean;
    releaseCheck?: (includePrerelease: boolean) => ReleaseCheck;
    diagnostics?: { preview: string; saved: boolean };
  } = {},
) {
  let settings = {
    roots: [] as string[],
    workspaces: options.settings?.workspaces ?? [] as Workspace[],
    recentScans: options.settings?.recentScans ?? [] as RecentScan[],
    excludedPaths: [] as string[],
    appearance: "dark",
    excludedNames: [] as string[],
    protectedProjects: [] as string[],
    includePrereleaseUpdates: false,
  };
  const commands: string[] = [];
  let automation: AutomationState = options.automation ?? {
    profiles: [], events: [], running: null, alerts: [],
    alertPrefs: { freeSpace: null, projectGrowth: null, storageGrowth: null, failures: false, recovery: false, cooldown: "half_hour" },
    nextCheckAtMs: 0, monitorNotice: null,
  };
  let nextProfileId = Math.max(0, ...automation.profiles.map((profile) => profile.id)) + 1;
  let history: HistoryDetail[] = [];
  let retention = 50;
  let nextId = 1;
  function record(report: Report, duration: number, request: ScanRequest) {
    const roots = request.kind.mode === "workspaces"
      ? settings.workspaces.filter((w) => request.kind.mode === "workspaces" && request.kind.ids.includes(w.id)).flatMap((w) => w.folders)
      : request.roots;
    const scope = { kind: request.kind, roots, exclusions: settings.excludedNames,
      protected_projects: settings.protectedProjects, traversal_policy_version: 2 };
    if (request.kind.mode === "project") {
      return { ...report, scope, projects: report.projects.filter((project) => roots.includes(project.path)) };
    }
    if (request.remember === false) return { ...report, scope };
    settings.recentScans = [{ label: "Folders", kind: request.kind, roots }, ...settings.recentScans]
      .filter((scan, i, entries) => entries.findIndex((item) => JSON.stringify(item) === JSON.stringify(scan)) === i);

    const candidates = report.projects.flatMap((project) => project.candidates);
    const incomplete = candidates.filter(
      (candidate) => !candidate.size_complete,
    ).length;
    const completedAtMs = Date.now();
    const categories: Record<string, number> = {};
    const ecosystems: Record<string, number> = {};
    for (const project of report.projects) {
      for (const candidate of project.candidates) {
        categories[candidate.category] =
          (categories[candidate.category] ?? 0) + candidate.logical_bytes;
        const ecosystem = candidate.ecosystem;
        ecosystems[ecosystem] =
          (ecosystems[ecosystem] ?? 0) + candidate.logical_bytes;
      }
    }
    history.unshift({
      entry: {
        id: nextId++,
        completed_at_ms: completedAtMs,
        duration_ms: duration,
        discovery_rule_version: report.discovery_rule_version,
        scope_key: JSON.stringify([
          report.discovery_rule_version,
          scope,
          settings.excludedNames,
          settings.protectedProjects,
        ]),
        root_hint: roots[0] ?? "",
        root_count: roots.length,
        project_count: report.projects.length,
        candidate_count: candidates.length,
        warning_count: report.warnings.length,
        incomplete_candidate_count: incomplete,
        directories: report.directories,
        complete: !incomplete && !report.warnings.length,
        totals: report.totals,
      },
      roots: [...roots],
      exclusions: [...settings.excludedNames],
      warnings: report.warnings,
      categories,
      ecosystems,
      project_details_available: true,
      largest_projects: report.projects
        .map((project) => ({
          ...project,
          candidate_count: project.candidates.length,
        }))
        .sort((a, b) => b.logical_bytes - a.logical_bytes),
    });
    history = history.slice(0, retention);
    return { ...report, scope, recentScans: settings.recentScans, completedAtMs };
  }
  let finishScan: (() => void) | undefined;
  await page.exposeFunction(
    "stackrinseTestInvoke",
    async (command: string, args: Record<string, unknown>) => {
      commands.push(command);
      switch (command) {
        case "get_settings":
          if (options.settingsError?.()) throw Error("Fixture settings could not be read.");
          return { ...settings, automation };
        case "check_for_updates":
          return options.releaseCheck?.(settings.includePrereleaseUpdates) ?? { installed: "0.2.0-alpha.1", status: "unsupported", latest: null };
        case "set_update_channel":
          settings = { ...settings, includePrereleaseUpdates: args.includePrerelease === true };
          return settings;
        case "open_release_page":
          return null;
        case "diagnostics_preview":
          return options.diagnostics?.preview ?? "{}";
        case "export_diagnostics":
          return options.diagnostics?.saved ?? false;
        case "list_volumes":
          return (typeof options.volumes === "function" ? options.volumes() : options.volumes) ?? { supported: false, volumes: [] };
        case "measure_containers":
          if (!options.containerReport) throw Error("No supported local Docker socket.");
          return options.containerReport();
        case "storage_catalog":
          return options.storage?.catalog ?? [];
        case "scan_developer_storage":
          if (!options.storage) throw Error("No developer storage fixture configured");
          return { ...options.storage.report, completedAtMs: Date.now() };
        case "automation_state":
          return automation;
        case "automation_preview": {
          const scope = args.scope as Scope;
          const paths = scope.kind === "folders" ? scope.roots
            : scope.kind === "workspaces" ? settings.workspaces.filter((w) => scope.ids.includes(w.id)).flatMap((w) => w.folders)
            : scope.kind === "storage" ? scope.locations.map((location) => location.path) : [];
          return paths.map((path) => ({ path, identity: "playwright-fixture" }));
        }
        case "automation_edit": {
          const edit = args.edit as AutomationEdit;
          if (edit.action === "save") {
            const existing = automation.profiles.find((p) => p.id === edit.id);
            const profile: Profile = {
              id: edit.id ?? nextProfileId++, name: edit.name, scope: edit.scope, remember: edit.remember,
              bindings: edit.preview,
              schedule: edit.schedule && { ...edit.schedule, nextAtMs: Date.now() + (edit.schedule.cadence === "weekly" ? 7 : 1) * 86_400_000 },
              lastSuccessAtMs: existing?.lastSuccessAtMs ?? null,
            };
            automation = { ...automation, profiles: [...automation.profiles.filter((p) => p.id !== profile.id), profile] };
          } else if (edit.action === "duplicate") {
            const source = automation.profiles.find((p) => p.id === edit.id)!;
            automation = { ...automation, profiles: [...automation.profiles, { ...source, id: nextProfileId++, name: edit.name, schedule: null, lastSuccessAtMs: null }] };
          } else if (edit.action === "remove") {
            automation = { ...automation, profiles: automation.profiles.filter((p) => p.id !== edit.id), events: automation.events.filter((e) => e.profileId !== edit.id) };
          } else if (edit.action === "pause") {
            automation = { ...automation, profiles: automation.profiles.map((p) => p.id === edit.id && p.schedule ? { ...p, schedule: { ...p.schedule, enabled: false } } : p) };
          } else if (edit.action === "rename") {
            automation = { ...automation, profiles: automation.profiles.map((p) => p.id === edit.id ? { ...p, name: edit.name } : p) };
          } else if (edit.action === "alerts") {
            automation = { ...automation, alertPrefs: edit.preferences, nextCheckAtMs: Date.now() + 300_000 };
          } else if (edit.action === "dismiss") {
            automation = { ...automation, alerts: automation.alerts.map((alert) => alert.id === edit.id ? { ...alert, dismissed: true } : alert) };
          }
          return automation;
        }
        case "automation_run": {
          const profile = automation.profiles.find((p) =>
            args.profileId === null || args.profileId === undefined ? p.schedule?.enabled : p.id === args.profileId
          );
          if (!profile) return { ...automation, nextCheckAtMs: Date.now() + 300_000 };
          const completed = Date.now();
          const report = profile.remember ? record(fixture.report, 1, {
            roots: profile.bindings.map((root) => root.path), kind: { mode: "folders" },
          }) : fixture.report;
          automation = {
            ...automation,
            profiles: automation.profiles.map((p) => p.id === profile.id
              ? { ...p, lastSuccessAtMs: completed, schedule: p.schedule && { ...p.schedule, nextAtMs: completed + 86_400_000 } }
              : p),
            events: [{ profileId: profile.id, atMs: completed, scheduled: args.profileId === null,
              status: "complete", detail: null, logicalBytes: report.totals.logical_bytes, historyId: profile.remember ? history[0]?.entry.id ?? null : null },
              ...automation.events],
          };
          return automation;
        }
        case "pick_folders":
          return !options.pickFolder || (await options.pickFolder()) ? options.folders ?? [fixture.root] : [];
        case "inspect_folders": {
          const paths = args.paths as string[];
          return paths.map((path) => {
            const parent = paths.find((root) => path.startsWith(root + "/"));
            return { path, canonical: path, problem: parent ? "Covered by " + parent : null };
          });
        }
        case "edit_workspace": {
          const edit = args.edit as Workspace & { action: string };
          if (edit.action === "remove") settings.workspaces = settings.workspaces.filter((w) => w.id !== edit.id);
          else {
            const workspace = { id: edit.id ?? Math.max(1, ...settings.workspaces.map((w) => w.id)) + 1, name: edit.name, folders: edit.folders };
            settings.workspaces = [...settings.workspaces.filter((w) => w.id !== workspace.id), workspace];
          }
          break;
        }
        case "open_folder":
          return;
        case "exclude_location":
          settings.excludedPaths.push(String(args.path));
          break;
        case "set_preferences":
          if (options.rejectPreferences)
            throw Error("Settings are busy. Try again.");
          settings = {
            ...settings,
            appearance: String(args.appearance),
            excludedNames: args.excludedNames as string[],
          };
          break;
        case "set_project_protection":
          settings.protectedProjects = settings.protectedProjects.filter(
            (path) => path !== args.path,
          );
          if (args.protected)
            settings.protectedProjects.push(String(args.path));
          break;
        case "scan": {
          options.onScan?.(args.request as ScanRequest);
          if (options.waitForCancel) {
            return new Promise((resolve) => {
              finishScan = () =>
                resolve({
                  ...fixture.report,
                  totals: { ...fixture.report.totals, reviewable_bytes: 0 },
                  cancelled: true,
                  insights: fixture.report.insights && {
                    ...fixture.report.insights,
                    complete: false,
                    cancelled: true,
                    investigate: [],
                  },
                });
            });
          }
          const started = performance.now();
          return record(
            options.scanReport?.() ?? fixture.report,
            Math.round(performance.now() - started),
            args.request as ScanRequest,
          );
        }
        case "history_list":
          if (options.historyError?.())
            throw Error("Scan history is unavailable");
          return { retention, entries: history.map((item) => item.entry) };
        case "history_detail":
          return history.find((item) => item.entry.id === args.id);
        case "history_remove":
          history = history.filter((item) => item.entry.id !== args.id);
          return;
        case "history_clear":
          history = [];
          return;
        case "history_set_retention":
          retention = Number(args.count);
          history = history.slice(0, retention);
          return;
        case "history_compare": {
          const before = history.find(
            (item) => item.entry.id === args.beforeId,
          )!;
          const after = history.find((item) => item.entry.id === args.afterId)!;
          const buckets = (
            left: Record<string, number>,
            right: Record<string, number>,
          ) =>
            [...new Set([...Object.keys(left), ...Object.keys(right)])].map(
              (name) => ({
                name,
                before: left[name] ?? 0,
                after: right[name] ?? 0,
              }),
            );
          const changes = (kind: "growth" | "decline" | "discovered" | "missing") => {
            const left = new Map(
              before.largest_projects.map((p) => [p.path, p.logical_bytes]),
            );
            const right = new Map(
              after.largest_projects.map((p) => [p.path, p.logical_bytes]),
            );
            const projects = [
              ...new Set([...left.keys(), ...right.keys()]),
            ].flatMap((path) => {
              const prior = left.get(path) ?? null,
                later = right.get(path) ?? null;
              const matches =
                kind === "growth" || kind === "decline"
                  ? prior !== null && later !== null && (kind === "growth" ? later > prior : later < prior)
                  : kind === "discovered"
                    ? prior === null
                    : later === null;
              return matches ? [{ path, before: prior, after: later }] : [];
            });
            return { count: projects.length, projects };
          };
          return {
            logical_bytes_delta:
              after.entry.totals.logical_bytes -
              before.entry.totals.logical_bytes,
            ecosystems: buckets(before.ecosystems, after.ecosystems),
            categories: buckets(before.categories, after.categories),
            growth: changes("growth"),
            decline: changes("decline"),
            discovered: changes("discovered"),
            no_longer_observed: changes("missing"),
          };
        }
        case "export_inventory":
          return options.exportReport?.(args) ?? false;
        case "cancel_scan":
          if (!finishScan || (options.cancelReady && !options.cancelReady()))
            return false;
          finishScan();
          return true;
        case "dry_run": {
          const paths = new Set(args.paths as string[]);
          const candidates = fixture.plan.candidates.filter((candidate) =>
            paths.has(candidate.path),
          );
          return {
            candidates,
            logical_bytes: candidates.reduce(
              (sum, candidate) => sum + candidate.logical_bytes,
              0,
            ),
          };
        }
        case "cleanup_activity": return [];
        case "clean": {
          const paths = new Set(args.paths as string[]);
          return fixture.plan.candidates
            .filter((candidate) => paths.has(candidate.path))
            .map((candidate) => ({
              path: candidate.path,
              logical_bytes: candidate.logical_bytes,
              method: args.method,
              error: null,
            }));
        }
        case "plugin:event|listen":
          return Number(args.handler);
        case "plugin:event|unlisten":
          return;
        default:
          throw Error("Unexpected desktop command " + command);
      }
      return settings;
    },
  );
  await page.addInitScript(() => {
    let handle = 0;
    const callbacks = new Map<number, (payload: unknown) => void>();
    const listeners = new Map<string, Set<number>>();
    Object.assign(window, {
      emitStackRinseEvent(event: string, payload: unknown) {
        for (const id of listeners.get(event) ?? []) {
          callbacks.get(id)?.({ event, payload, id });
        }
      },
      stackRinseTestListenerCount: () => callbacks.size,
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
        invoke: (command: string, args: Record<string, unknown> = {}) => {
          if (command === "plugin:event|listen") {
            const event = String(args.event);
            const handlers = listeners.get(event) ?? new Set<number>();
            handlers.add(Number(args.handler));
            listeners.set(event, handlers);
          }
          return (
            window as unknown as {
              stackrinseTestInvoke: (
                cmd: string,
                args: object,
              ) => Promise<unknown>;
            }
          ).stackrinseTestInvoke(command, args);
        },
        transformCallback(callback: (payload: unknown) => void) {
          callbacks.set(++handle, callback);
          return handle;
        },
        unregisterCallback(id: number) { callbacks.delete(id); },
      },
      __TAURI_EVENT_PLUGIN_INTERNALS__: {
        unregisterListener(event: string, id: number) {
          const handlers = listeners.get(event);
          if (!handlers?.delete(id)) return;
          callbacks.delete(id);
          if (handlers.size === 0) listeners.delete(event);
        },
      },
    });
  });
  return commands;
}

export async function startFolderScan(page: Page) {
  if (await page.getByRole("button", { name: "New scan", exact: true }).isVisible()) {
    await page.getByRole("button", { name: "New scan", exact: true }).click();
  }
  const start = page.getByRole("button", { name: "Start scan", exact: true });
  if (!(await page.getByRole("button", { name: "Clear selection" }).isVisible())) {
    await page.getByRole("button", { name: "Add folders", exact: true }).click();
  }
  await start.click();
}
