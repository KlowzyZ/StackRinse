import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowRight, ChartNoAxesCombined, CircleAlert, Database, FolderOpen, Layers3, LockKeyhole, TrendingUp } from "lucide-react";
import { compatibleScans, formatScanDate, signedBytes, type Comparison, type HistoryEntry } from "./history-api";
import { basename, bytes, riskName, type Candidate } from "./model";
import { Empty } from "./shared";

type Ranked = { label: string; logical_bytes: number };
type Domain = "projects" | "developer_storage";
type OpenProject = (path: string, artifact?: string, source?: HTMLButtonElement) => void;

export interface ProjectInsights {
  version: number;
  complete: boolean;
  cancelled: boolean;
  logical_bytes: number;
  protected_bytes: number;
  incomplete_candidates: number;
  expensive_or_unknown: number;
  warnings: number;
  largest: Array<{
    path: string;
    name: string;
    logical_bytes: number;
    protected_bytes: number;
    incomplete_candidates: number;
  }>;
  investigate: Array<Pick<Candidate, "path" | "logical_bytes" | "category" | "ecosystem" | "classification" | "cost" | "rebuild"> & { project: string; evidence: string; command_hint?: string }>;
  ecosystems: Ranked[];
  categories: Ranked[];
}

export interface SharedInsights {
  version: number;
  complete: boolean;
  logical_bytes: number;
  incomplete_locations: number;
  tools: Ranked[];
  classes: Ranked[];
}

function RankedRows({ items, total, action }: {
  items: Ranked[];
  total: number;
  action?: (label: string) => void;
}) {
  if (!items.length) return <p className="insightEmpty">No bytes observed in this breakdown.</p>;
  return <ul className="insightRows">
    {items.map((item) => {
      const label = <><span>{item.label}</span><b className="mono">{bytes(item.logical_bytes)}</b></>;
      return <li key={item.label}>
        {action ? <button className="insightRow" onClick={() => action(item.label)}>{label}<ArrowRight size={14} /></button>
          : <div className="insightRow">{label}</div>}
        {total > 0 && <progress aria-hidden="true" value={Math.min(item.logical_bytes, total)} max={total} />}
      </li>;
    })}
  </ul>;
}

function latestPair(entries: HistoryEntry[], domain: Domain) {
  const ofDomain = entries.filter((entry) => (entry.domain ?? "projects") === domain);
  for (const after of ofDomain) {
    const before = compatibleScans(ofDomain, after)[0];
    if (before) return { after, before };
  }
  return null;
}

function SavedChanges({ entries, domain, openHistory, openProject, hasProject, focusTool }: {
  entries: HistoryEntry[];
  domain: Domain;
  openHistory: (id?: number) => void;
  openProject: OpenProject;
  hasProject: (path: string) => boolean;
  focusTool: (label: string) => void;
}) {
  const pair = useMemo(() => latestPair(entries, domain), [entries, domain]);
  const beforeId = pair?.before.id;
  const afterId = pair?.after.id;
  const [answer, setAnswer] = useState<{ before: number; after: number; result?: Comparison; error?: boolean } | null>(null);
  useEffect(() => {
    if (beforeId === undefined || afterId === undefined) return;
    let live = true;
    invoke<Comparison>("history_compare", { beforeId, afterId }).then(
      (result) => { if (live) setAnswer({ before: beforeId, after: afterId, result }); },
      () => { if (live) setAnswer({ before: beforeId, after: afterId, error: true }); },
    );
    return () => { live = false; };
  }, [beforeId, afterId]);
  const current = answer?.before === beforeId && answer?.after === afterId ? answer : null;
  const result = current?.result;
  const growing = result?.growth?.projects ?? [];
  const declining = result?.decline?.projects ?? [];
  const shares = result?.largest_three_share;
  return <section className="panel insightPanel" aria-labelledby="insight-history">
    <header className="sectionHead">
      <div><TrendingUp /><h2 id="insight-history">Change across saved scans</h2></div>
      <button className="linkBtn" onClick={() => openHistory(pair?.after.id)}>Open History <ArrowRight size={14} /></button>
    </header>
    {!pair ? <p className="insightEmpty">Save two complete measurements of the same scope to compare observed storage.</p>
      : <>
        <p className="insightContext">{formatScanDate(pair.before.completed_at_ms)} → {formatScanDate(pair.after.completed_at_ms)} · {pair.after.root_hint}</p>
        {current?.error ? <p className="insightEmpty" role="alert">The saved comparison is unavailable.</p>
          : !result ? <p className="insightEmpty" role="status">Comparing compatible measurements…</p>
          : <div className="insightHistory">
            <div className="insightMetrics">
              <div><small>Logical size change</small><strong className="mono">{signedBytes(result.logical_bytes_delta)}</strong></div>
              {shares && <div><small>Share held by the three largest projects</small><strong className="mono">{(shares.before_basis_points / 100).toLocaleString()}% → {(shares.after_basis_points / 100).toLocaleString()}%</strong></div>}
            </div>
            {domain === "projects" && (growing.length > 0 || declining.length > 0) &&
              <div className="insightColumns">
                {([["Growing projects", growing], ["Decreasing project storage", declining]] as const).map(([label, rows]) => (
                  <section key={label}>
                    <h3>{label}</h3>
                    <ul className="insightRows">
                      {rows.slice(0, 4).map((row) => {
                        const content = <><span title={row.path}>{basename(row.path)}</span><b className="mono">{signedBytes((row.after ?? 0) - (row.before ?? 0))}</b></>;
                        return <li key={row.path}>{hasProject(row.path)
                          ? <button className="insightRow" data-return-target={`change:${label}:${row.path}`} onClick={(event) => openProject(row.path, undefined, event.currentTarget)}>{content}<ArrowRight size={14}/></button>
                          : <div className="insightRow">{content}</div>}</li>;
                      })}
                    </ul>
                    {!rows.length && <p className="insightEmpty">No changes in this direction.</p>}
                  </section>
                ))}
              </div>}
            {!!result.storage_changes?.length && <ul className="insightRows">
              {result.storage_changes.map((row) => <li key={row.id}>
                <button className="insightRow" onClick={() => focusTool(row.label.split(" · ", 1)[0]!)}><span>{row.label}</span><b className="mono">{signedBytes(row.after - row.before)}</b><ArrowRight size={14} /></button>
              </li>)}
            </ul>}
            <p className="insightContext">Deltas describe what the two scans observed. Paths can also move or disappear between scans.</p>
          </div>}
      </>}
  </section>;
}

export function StorageInsights({
  project, shared, projectStale, sharedStale, entries, startProjectScan, openShared, openHistory, openProject, hasProject, explore,
}: {
  project?: ProjectInsights;
  shared?: SharedInsights;
  projectStale: boolean;
  sharedStale: boolean;
  entries: HistoryEntry[];
  startProjectScan: () => void;
  openShared: (query?: string) => void;
  openHistory: (id?: number) => void;
  openProject: OpenProject;
  hasProject: (path: string) => boolean;
  explore: (field: "category" | "ecosystem", label: string) => void;
}) {
  const [domain, setDomain] = useState<Domain>("projects");
  const [breakdown, setBreakdown] = useState<"ecosystem" | "category">("ecosystem");
  const [priorities, setPriorities] = useState(true);
  const saved = <SavedChanges entries={entries} domain={domain} openHistory={openHistory} openProject={openProject} hasProject={hasProject} focusTool={openShared} />;
  return <div className="insights">
    <div className="scanModes" role="group" aria-label="Storage domain">
      <button aria-pressed={domain === "projects"} onClick={() => setDomain("projects")}><FolderOpen size={17} /> Project artifacts</button>
      <button aria-pressed={domain === "developer_storage"} onClick={() => setDomain("developer_storage")}><Database size={17} /> Shared developer storage</button>
    </div>
    {domain === "projects" ? !project ? <section className="panel insightPanel">
      <Empty Icon={ChartNoAxesCombined} title="Measure projects to see current insights">
        Rankings and investigation priorities are derived from the current project inventory.
      </Empty>
      <button className="linkBtn insightCta" data-return-target="new-scan" onClick={startProjectScan}>Choose a scan scope <ArrowRight size={14} /></button>
    </section> : <>
      {projectStale && <p className="insightWarning" role="status"><CircleAlert size={17} /> Preferences changed. Run a new scan to refresh the observations and priorities.</p>}
      {!project.complete && <p className="insightWarning" role="status"><CircleAlert size={17} />
        {project.cancelled ? "Scan cancelled." : "Partial project inventory."} {project.incomplete_candidates} incomplete candidates and {project.warnings} scan warnings. Investigation priorities require a complete scan.
      </p>}
      <div className="insightColumns">
        <section className="panel insightPanel" aria-labelledby="insight-largest">
          <header className="sectionHead"><div><FolderOpen /><h2 id="insight-largest">Largest projects</h2></div><span className="eyelabel">Logical bytes</span></header>
          <ul className="insightRows">
            {project.largest.map((row) => <li key={row.path}>
              <button className="insightRow" data-return-target={`largest:${row.path}`} onClick={(event) => openProject(row.path, undefined, event.currentTarget)}>
                <span><strong>{row.name}</strong><small>{row.incomplete_candidates ? "Partial measurement" : ""}{row.incomplete_candidates && row.protected_bytes ? " · " : ""}{row.protected_bytes > 0 ? bytes(row.protected_bytes) + " protected" : ""}</small></span>
                <b className="mono">{bytes(row.logical_bytes)}</b><ArrowRight size={14} />
              </button>
              {project.logical_bytes > 0 && <progress aria-hidden="true" max={project.logical_bytes} value={Math.min(row.logical_bytes, project.logical_bytes)} />}
            </li>)}
          </ul>
          {!project.largest.length && <p className="insightEmpty">No project artifacts with measurable bytes were observed.</p>}
          <p className="insightContext insightProtected"><LockKeyhole size={14} /> {bytes(project.protected_bytes)} in protected or incomplete candidates</p>
        </section>
        <section className="panel insightPanel" aria-labelledby="insight-breakdown">
          <header className="sectionHead"><div><Layers3 /><h2 id="insight-breakdown">Storage concentration</h2></div>
            <select value={breakdown} aria-label="Project storage breakdown" onChange={(event) => setBreakdown(event.target.value === "category" ? "category" : "ecosystem")}>
              <option value="ecosystem">By ecosystem</option><option value="category">By artifact category</option>
            </select>
          </header>
          <RankedRows items={breakdown === "ecosystem" ? project.ecosystems : project.categories} total={project.logical_bytes} action={(label) => explore(breakdown, label)} />
          <p className="insightContext">Shares are based on {bytes(project.logical_bytes)} of observed project artifacts.</p>
        </section>
      </div>
      {saved}
      <section className="panel insightPanel" aria-labelledby="investigation-title">
        <header className="sectionHead"><div><ChartNoAxesCombined /><h2 id="investigation-title">Where to investigate first</h2></div>
          <label className="insightToggle"><input type="checkbox" checked={priorities} onChange={(event) => setPriorities(event.target.checked)} /> Show priorities</label>
        </header>
        {priorities && <><p className="insightContext">Largest complete candidates with recorded artifact evidence. High or unknown rebuild effort was recorded for {project.expensive_or_unknown} {project.expensive_or_unknown === 1 ? "candidate" : "candidates"}.</p>
          {!projectStale && project.complete && project.investigate.length ? <ol className="insightInvestigate">
            {project.investigate.map((row) => <li key={row.path}>
              <div className="insightItemTitle"><button className="linkBtn" data-return-target={`artifact:${row.path}`} onClick={(event) => openProject(row.project, row.path, event.currentTarget)}>{basename(row.project)} · {basename(row.path)} <ArrowRight size={14} /></button><b className="mono">{bytes(row.logical_bytes)}</b></div>
              <p>{row.ecosystem} · {row.category} · {riskName[row.classification]}</p>
              <details><summary>Detection evidence and regeneration</summary><p>{row.evidence}</p><p><strong>{row.cost === "unknown" ? "Unknown" : row.cost[0]!.toUpperCase() + row.cost.slice(1)} rebuild effort.</strong> {row.rebuild}</p>{row.command_hint && <p>Example when the original configuration still matches · <code>{row.command_hint}</code></p>}</details>
            </li>)}
          </ol> : <p className="insightEmpty">{projectStale || !project.complete ? "Run a new, complete scan to see a ranking." : "No complete and unprotected candidates meet the evidence requirements."}</p>}
        </>}
      </section>
    </> : !shared ? <section className="panel insightPanel">
      <Empty Icon={Database} title="Measure selected developer storage">
        See how much logical storage comes from shared dependencies, caches, toolchains, and installed SDKs.
      </Empty>
      <button className="linkBtn insightCta" onClick={() => openShared()}>Open Developer Storage <ArrowRight size={14} /></button>
    </section> : <>
      {sharedStale && <p className="insightWarning" role="status"><CircleAlert size={17} /> Preferences changed. Measure developer storage again to refresh these observations.</p>}
      {!shared.complete && <p className="insightWarning" role="status"><CircleAlert size={17} /> Partial developer storage measurement · {shared.incomplete_locations} locations with unreadable entries.</p>}
      <div className="insightColumns">
        <section className="panel insightPanel" aria-labelledby="insight-tools">
          <header className="sectionHead"><div><Database /><h2 id="insight-tools">Largest developer tools</h2></div><button className="linkBtn" onClick={() => openShared()}>Developer Storage <ArrowRight size={14} /></button></header>
          <RankedRows items={shared.tools} total={shared.logical_bytes} action={openShared} />
        </section>
        <section className="panel insightPanel" aria-labelledby="insight-ownership">
          <header className="sectionHead"><div><Layers3 /><h2 id="insight-ownership">Storage by ownership</h2></div></header>
          <RankedRows items={shared.classes} total={shared.logical_bytes} />
          <p className="insightContext">{bytes(shared.logical_bytes)} after hard-link deduplication within this measurement. Shared stores and installations are informational.</p>
        </section>
      </div>
    </>}
    {(domain !== "projects" || !project) && saved}
  </div>;
}
