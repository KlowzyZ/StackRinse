import { useEffect, useMemo, useState } from "react";
import { ArrowRight, Database, HardDrive, RefreshCw, ScanLine } from "lucide-react";
import { bytes } from "./model";
import { locationPath } from "./scan-model";
import { Empty } from "./shared";
import type { SharedInsights } from "./storage-insights";
import { ExportControl } from "./export-control";

export const classes = {
  shared_cache: "Shared cache",
  shared_dependencies: "Shared dependencies",
  toolchain: "Installed toolchain",
  sdk: "Installed SDK",
} as const;
export type StorageClass = keyof typeof classes;
export type StorageKey = { id: string; path: string };
export type StorageLocation = StorageKey & {
  tool: string;
  label: string;
  class: StorageClass;
  provenance: string;
  evidence: string;
};
export type StorageObservation = StorageLocation & {
  logical_bytes: number;
  duplicate_bytes: number;
  directories: number;
  files: number;
  skipped: number;
  incomplete: number;
  covered_by: string | null;
};
export type StorageReport = {
  storage_rule_version: number;
  storage_traversal_version: number;
  observations: StorageObservation[];
  cancelled: boolean;
  complete: boolean;
  unique_logical_bytes: number;
  historyNotice?: string | null;
  completedAtMs?: number;
  insights?: SharedInsights;
};

function locationCount(count: number) {
  return count.toLocaleString() + (count === 1 ? " location" : " locations");
}

export function StorageOverview({ report, open }: {
  report: StorageReport | null; open: () => void;
}) {
  return <section className="panel storageSummary" aria-label="Developer storage overview">
    <header className="sectionHead">
      <div><Database /> Developer Storage</div>
      <button className="linkBtn" onClick={open}>Explore developer storage <ArrowRight size={14} /></button>
    </header>
    {report ? <p className="prefHint">
      <strong>{bytes(report.unique_logical_bytes)}</strong> observed logical after link deduplication
      {" · "}{locationCount(report.observations.length)} selected
      {!report.complete && " · Partial observation"}
    </p> : <p className="prefHint">Measure shared caches, dependency stores, and installed toolchains separately from project artifacts.</p>}
  </section>;
}

export function DeveloperStorage({
  locations, report, busy, catalogError, refresh, start, filterDrive, focusTool, openContainers,
}: {
  locations: StorageLocation[] | null;
  report: StorageReport | null;
  busy: boolean;
  catalogError: string;
  refresh: () => void;
  start: (selected: StorageKey[], remember: boolean) => void;
  filterDrive: string | null;
  openContainers: () => void;
  focusTool?: { value: string } | null;
}) {
  const [query, setQuery] = useState("");
  useEffect(() => {
    if (focusTool) setQuery(focusTool.value);
  }, [focusTool]);
  const [category, setCategory] = useState("");
  const [selected, setSelected] = useState<StorageKey[]>([]);
  const [remember, setRemember] = useState(false);
  const [sort, setSort] = useState("tool");
  const measurements = useMemo(
    () => new Map(report?.observations.map((row) => [row.id, row])),
    [report],
  );
  const list = locations ?? [];
  const currentSelection = selected.filter((key) => list.some((row) => row.id === key.id && row.path === key.path));
  const changedSelection = selected.length !== currentSelection.length;
  const search = query.trim().toLowerCase();
  const visible = list.filter((item) =>
    (!category || category === item.class) &&
    (!search || [item.tool, item.label, item.path].some((part) => part.toLowerCase().includes(search))) &&
    (!filterDrive || locationPath(item.path).toUpperCase().startsWith(filterDrive.toUpperCase())),
  ).sort((a, b) => sort === "size"
    ? (measurements.get(b.id)?.logical_bytes ?? -1) - (measurements.get(a.id)?.logical_bytes ?? -1)
    : a.tool.localeCompare(b.tool));
  return <div className="developerStorage">
    {report && <section className="panel storageMeasurement" aria-label="Current developer storage measurement">
      <div>
        <span className="eyelabel">Observed logical after link deduplication</span>
        <strong>{bytes(report.unique_logical_bytes)}</strong>
        <small>{locationCount(report.observations.length)}{!report.complete ? " · Partial observation" : ""}</small>
      </div>
      <div>
        <p>Shared files can also appear in project inventories. These totals describe separate scopes.</p>
        {!report.cancelled && <ExportControl key={report.completedAtMs} source={{ kind: "developerStorage" }} disabled={busy} />}
        {report.cancelled && <p role="status">Measurement cancelled. This partial observation stays outside history and export.</p>}
        {report.historyNotice && <p role="status">{report.historyNotice}</p>}
      </div>
    </section>}
    <div className="scanLayout">
      <section className="panel locationPanel" aria-label="Developer storage locations">
        <header className="sectionHead">
          <div><HardDrive /> Recognized locations</div>
          <button className="linkBtn" onClick={openContainers}>Container storage <ArrowRight size={14} /></button>
          <button className="linkBtn" onClick={refresh} disabled={busy}><RefreshCw size={14} /> Refresh locations</button>
        </header>
        {catalogError && <p className="prefHint locationProblem" role="alert">{catalogError}</p>}
        {filterDrive && <p className="prefHint">Showing locations on <code>{filterDrive}</code>. Open Developer Storage from the sidebar to reset.</p>}
        {list.length > 0 && <div className="developerFilters">
          <input aria-label="Search developer storage" placeholder="Search tools or paths…" value={query} onChange={(event) => setQuery(event.target.value)} />
          <select aria-label="Storage classification" value={category} onChange={(event) => setCategory(event.target.value)}>
            <option value="">All classifications</option>
            {Object.entries(classes).map(([key, label]) => <option value={key} key={key}>{label}</option>)}
          </select>
          <select aria-label="Sort storage locations" value={sort} onChange={(event) => setSort(event.target.value)}>
            <option value="tool">Sort by tool</option>
            <option value="size">Largest measured</option>
          </select>
        </div>}
        {!locations && !catalogError ? <p className="prefHint" role="status">Checking known developer locations…</p> :
          !visible.length && <Empty Icon={Database} title={list.length ? "No matching locations" : "No recognized locations"}>
            {list.length ? "Change the search or classification filter." : "StackRinse lists supported cache, dependency store, and installation layouts here."}
          </Empty>}
        <ul className="locationList">
          {visible.map((item) => {
            const measured = measurements.get(item.id);
            const row = measured?.path === item.path ? measured : undefined;
            const checked = currentSelection.some((key) => key.id === item.id);
            return <li className="developerLocation" key={item.id}>
              <div className="developerLocationHead">
                <label className="workspaceChoice">
                  <input type="checkbox" checked={checked} disabled={busy} onChange={() => setSelected(
                    checked ? selected.filter((key) => key.id !== item.id)
                      : [...selected.filter((key) => key.id !== item.id), { id: item.id, path: item.path }],
                  )} />
                  <span><strong>{item.tool} · {item.label}</strong><small>{classes[item.class]}</small></span>
                </label>
                <div className="developerSize">
                  <strong className="mono">{row?.covered_by ? "Covered" : row ? bytes(row.logical_bytes) : "Unmeasured"}</strong>
                  {!!row?.incomplete && <small>Partial measurement</small>}
                </div>
              </div>
              <p className="mono developerPath">{item.path}</p>
              <details>
                <summary>Scope and evidence</summary>
                <p>{item.provenance} · {item.evidence}</p>
                {row && <p>
                  {row.covered_by ? "Measured under " + row.covered_by : bytes(row.duplicate_bytes) + " repeated-link bytes · " + row.skipped.toLocaleString() + " entries skipped"}
                  {row.incomplete > 0 && " · " + row.incomplete.toLocaleString() + " unreadable entries"}
                </p>}
              </details>
            </li>;
          })}
        </ul>
      </section>
      <section className="panel scopePanel" aria-label="Developer storage scope">
        <span className="eyelabel">Measurement scope</span>
        <strong>{locationCount(currentSelection.length)}</strong>
        <p>Choose which locations to measure. Shared stores and installations are informational and stay outside cleanup review.</p>
        {changedSelection && <p className="locationProblem" role="alert">A selected location changed. Review the current catalog and select it again.</p>}
        <label className="rememberScope">
          <input type="checkbox" checked={remember} disabled={busy} onChange={(event) => setRemember(event.target.checked)} />
          Save this measurement in History
        </label>
        <button className="primary" disabled={busy || changedSelection || !currentSelection.length} onClick={() => start(currentSelection, remember)}><ScanLine size={16} /> Measure selected</button>
        {!!selected.length && <button className="linkBtn" onClick={() => setSelected([])} disabled={busy}>Clear selection</button>}
      </section>
    </div>
  </div>;
}
