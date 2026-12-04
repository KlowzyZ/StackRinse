import type { ContainerReport } from "../src/container-storage";
import type { Page } from "@playwright/test";
import type { scanFixture } from "./workspace";
import type { HistoryDetail } from "../src/history-api";
import type { StorageLocation, StorageReport } from "../src/developer-storage";
import type { Report } from "../src/model";
import type { ScanRequest, RecentScan, VolumeInventory, Workspace } from "../src/scan-model";

// Test-only adapter for the Tauri IPC transport. The page receives the actual
// CLI report. The production bundle never imports this module.
export async function connectDesktop(
  page: Page,
  fixture: ReturnType<typeof scanFixture>,
  options: {
    waitForCancel?: boolean;
    rejectPreferences?: boolean;
    cancelReady?: () => boolean;
    settings?: { workspaces?: Workspace[]; recentScans?: RecentScan[] };
    volumes?: VolumeInventory | (() => VolumeInventory);
    folders?: string[];
    containerReport?: () => ContainerReport;
    storage?: { catalog: StorageLocation[]; report: StorageReport };
    onScan?: (request: ScanRequest) => void;
    pickFolder?: () => Promise<boolean>;
    scanReport?: () => Report;
    historyError?: () => boolean;
    recoveryError?: () => boolean;
    exportReport?: (args: Record<string, unknown>) => boolean;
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
  };
  const commands: string[] = [];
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
          break;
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
        case "recovery_journal":
          if (options.recoveryError?.()) throw Error("The recovery journal could not be verified.");
          return { items: [], totalItems: 0, quarantinedBytes: 0, restoredBytes: 0, attention: 0 };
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
        case "plugin:event|listen":
          return 1;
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
    const listeners = new Map<string, number>();
    Object.assign(window, {
      emitStackRinseEvent(event: string, payload: unknown) {
        const handler = listeners.get(event);
        if (handler !== undefined) callbacks.get(handler)?.({ event, payload });
      },
      __TAURI_INTERNALS__: {
        metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
        invoke: (command: string, args: Record<string, unknown> = {}) => {
          if (command === "plugin:event|listen") listeners.set(String(args.event), Number(args.handler));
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
      __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener() {} },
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
