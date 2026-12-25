import { CandidateList } from "./candidate-list";
import { useDeferredValue, useMemo } from "react";
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Copy,
  Ellipsis,
  FolderOpen,
  RefreshCw,
  Folder,
  FolderSearch,
  Layers3,
  LockKeyhole,
  Search,
  Shield,
  SlidersHorizontal,
} from "lucide-react";
import {
  activity,
  basename,
  bytes,
  riskName,
  type Project,
  type Risk,
} from "./model";
import { formatScanDate } from "./history-api";
import { Empty, ProjectRow, RiskLabel } from "./shared";

export type ChartFilter = { field: "category" | "ecosystem" | "drive"; value: string };

export const initialExplorer = { query: "", days: 0, minimum: 0, tech: "", risk: "", sort: "size", page: 0 };
type ExplorerState = typeof initialExplorer;

// English uses Unicode default lowercasing. Preserve locale-specific mappings elsewhere.
const englishCaseMapping = new Intl.Locale(new Intl.Collator().resolvedOptions().locale).language === "en";
const normalizeProjectSearch = englishCaseMapping
  ? (value: string) => value.toLowerCase()
  : (value: string) => value.toLocaleLowerCase();

export function Explorer({
  projects,
  selectSafe, locked,
  scanned,
  open,
  state,
  setState,
  chartFilter,
  clearChart,
  displayPath,
}: {
  projects: Project[];
  locked: boolean;
  selectSafe: (paths: string[]) => void;
  scanned: boolean;
  state: ExplorerState;
  setState: (state: ExplorerState) => void;
  chartFilter: ChartFilter | null;
  clearChart: () => void;
  displayPath: (path: string) => string;
  open: (p: Project, button?: HTMLButtonElement) => void;
}) {
  const { query, tech, risk, sort, page, days, minimum } = state;
  const search = useDeferredValue(normalizeProjectSearch(query));
  const ecosystems = useMemo(
    () => [...new Set(projects.flatMap((p) => p.ecosystems))].sort(),
    [projects],
  );
  const matchesArtifact = useMemo(() => (c: Project["candidates"][number]) =>
    (!tech || c.ecosystem === tech) && (!risk || c.classification === risk)
    && c.logical_bytes >= minimum
    && (!chartFilter || chartFilter.field === "drive" || c[chartFilter.field] === chartFilter.value),
    [tech, risk, minimum, chartFilter]);
  const matching = useMemo(() => {
    const cutoff = Date.now() / 1000 - days * 86400;
    return projects.filter(p =>
      (!search || normalizeProjectSearch(displayPath(p.path)).includes(search)) &&
      (!days || (p.last_activity !== null && p.last_activity <= cutoff)) &&
      (!tech || p.ecosystems.includes(tech)) &&
      (chartFilter?.field !== "drive" || displayPath(p.path).toLowerCase().startsWith(chartFilter.value.toLowerCase())) &&
      ((!minimum && !risk && (!chartFilter || chartFilter.field === "drive")) || p.candidates.some(matchesArtifact))
    );
  }, [projects, search, days, tech, minimum, risk, chartFilter, displayPath, matchesArtifact]);
  const safePaths = useMemo(() => matching.flatMap(p => p.protected ? [] :
    p.candidates.filter(c => c.size_complete && c.classification === "rebuildable" && matchesArtifact(c)).map(c => c.path)
  ), [matching, matchesArtifact]);
  const filtered = useMemo(
    () => matching.slice().sort(
      sort === "size"
        ? (a, b) => b.logical_bytes - a.logical_bytes
        : sort === "activity"
          ? (a, b) => (b.last_activity || 0) - (a.last_activity || 0)
          : (a, b) => a.name.localeCompare(b.name),
    ),
    [matching, sort],
  );
  const per = 40,
    pages = Math.max(1, Math.ceil(filtered.length / per)),
    current = Math.min(page, pages - 1);
  return (
    <section className="panel">
      <div className="filters">
        <label className="search">
          <Search size={16} />
          <input
            aria-label="Search projects"
            placeholder="Search projects or paths…"
            value={query}
            onChange={(e) => {
              setState({ ...state, query: e.target.value, page: 0 });
            }}
          />
        </label>
        <select
          aria-label="Technology filter"
          value={tech}
          onChange={(e) => {
            setState({ ...state, tech: e.target.value, page: 0 });
          }}
        >
          <option value="">All technologies</option>
          {ecosystems.map((s) => (
            <option key={s}>{s}</option>
          ))}
        </select>
        <select
          aria-label="Safety filter"
          value={risk}
          onChange={(e) => {
            setState({ ...state, risk: e.target.value, page: 0 });
          }}
        >
          <option value="">All classifications</option>
          {Object.entries(riskName).map(([k, v]) => (
            <option key={k} value={k}>
              {v}
            </option>
          ))}
        </select>
        <select aria-label="Manifest age" value={days} onChange={e => setState({ ...state, days: Number(e.target.value), page: 0 })}>
          <option value={0}>Any manifest age</option>
          {[7,30,90,180,365].map(n => <option key={n} value={n}>Unchanged for {n}+ days</option>)}
        </select>
        <select aria-label="Minimum artifact size" value={minimum} onChange={e => setState({ ...state, minimum: Number(e.target.value), page: 0 })}>
          <option value={0}>Any artifact size</option>
          {[1,10,100,500,1024].map(n => <option key={n} value={n * 1048576}>At least {n} MiB</option>)}
        </select>
        <select
          aria-label="Sort projects"
          value={sort}
          onChange={(e) => {
            setState({ ...state, sort: e.target.value, page: 0 });
          }}
        >
          <option value="size">Largest first</option>
          <option value="activity">Latest manifest change</option>
          <option value="name">Name A–Z</option>
        </select>
      </div>
      {scanned && <div className="bulkReview">
        <span>Across all matching projects</span>
        <button disabled={locked || !safePaths.length || search !== normalizeProjectSearch(query)}
          onClick={() => selectSafe(safePaths)}>Review all Safe ({safePaths.length})</button>
      </div>}
      {chartFilter && <div className="prefRow"><span>From storage overview · {chartFilter.value}</span><button className="linkBtn" onClick={clearChart}>Clear chart filter</button></div>}
      <header className="sectionHead">
        <div>
          <Folder />
          {filtered.length} {filtered.length === 1 ? "project" : "projects"}
        </div>
        <span className="eyelabel">Candidate size</span>
      </header>
      {filtered.slice(current * per, (current + 1) * per).map((p) => (
        <ProjectRow p={p} key={p.path} open={open} displayPath={displayPath} />
      ))}
      {!filtered.length && (
        <Empty
          Icon={FolderSearch}
          title={
            projects.length
              ? "No matching projects"
              : scanned
                ? "No projects discovered"
                : "Ready to scan"
          }
        >
          {projects.length
            ? "Try another search or filter."
            : "Scan a workspace folder to build your inventory."}
        </Empty>
      )}
      {pages > 1 && (
        <div className="pagination">
          <button
            aria-label="Previous page"
            disabled={!current}
            onClick={() => setState({ ...state, page: current - 1 })}
          >
            <ArrowLeft />
          </button>
          Page {current + 1} of {pages}
          <button
            aria-label="Next page"
            disabled={current + 1 === pages}
            onClick={() => setState({ ...state, page: current + 1 })}
          >
            <ArrowRight />
          </button>
        </div>
      )}
    </section>
  );
}
const costs = {
  low: "Local regeneration with modest work.",
  medium: "Rebuilding or reinstalling dependencies may take additional work.",
  high: "A substantial rebuild or environment setup may be needed.",
  unknown: "Rebuild effort could not be established.",
};
export function ProjectDetails({
  p,
  observedAt,
  focusedArtifact,
  preference,
  protect,
  locked,
  reviewLocked,
  displayPath,
  openFolder,
  copyPath,
  exclude,
  rescan,
  selected,
  toggle,
  review,
}: {
  p: Project;
  observedAt?: number;
  focusedArtifact?: string | null;
  preference: boolean;
  protect: () => void;
  locked: boolean;
  reviewLocked: boolean;
  displayPath: (path: string) => string;
  openFolder: (path: string) => void;
  copyPath: (path: string) => void;
  exclude: (path: string) => void;
  rescan: () => void;
  selected: Set<string>;
  toggle: (s: string) => void;
  review: () => void;
}) {
  const protectedNow = p.protected || preference;
  const fixedReason =
    p.boundary_reason ||
    (p.protected && !preference
      ? "Protected by a parent folder preference."
      : null);
  return (
    <>
      <div className="projectTools" aria-label="Project actions">
        <button onClick={() => openFolder(p.path)}><FolderOpen size={15} /> Open project folder</button>
        <button onClick={rescan} disabled={locked}><RefreshCw size={15} /> Rescan project</button>
        <details className="locationMenu">
          <summary aria-label="More project actions"><Ellipsis size={17} /></summary>
          <div>
            <button onClick={() => copyPath(p.path)}><Copy size={14} /> Copy path</button>
            <button onClick={() => exclude(p.path)} disabled={locked || reviewLocked}>Exclude this folder</button>
          </div>
        </details>
      </div>
      <section className="panel projectMeta">
        <div>
          <span className="eyelabel">Logical candidate size</span>
          <strong>
            {bytes(p.logical_bytes)}
            {p.candidates.some((c) => !c.size_complete) && " observed"}
          </strong>
        </div>
        <div>
          <span className="eyelabel">Technologies</span>
          <strong>{p.ecosystems.join(", ")}</strong>
        </div>
        <div>
          <span className="eyelabel">Manifest modified</span>
          <strong>{activity(p)}</strong>
        </div>
        {fixedReason ? (
          <div className="protectionNote">
            <span>
              <LockKeyhole size={14} />{" "}
              {p.boundary_reason
                ? "Repository protection"
                : "Inherited protection"}
            </span>
            <small>{fixedReason}</small>
          </div>
        ) : (
          <button disabled={locked} aria-pressed={preference} onClick={protect}>
            <Shield size={15} />
            {preference ? "Remove protection preference" : "Protect project"}
          </button>
        )}
      </section>
      <div className="projectObservation">
        {observedAt !== undefined && <span>Observed in this scan · {formatScanDate(observedAt)}</span>}
        {!!p.lockfiles?.length && <span>Observed lockfiles / checksums · {p.lockfiles.join(", ")}</span>}
      </div>
      <section className="panel">
        <header className="sectionHead">
          <div>
            <Layers3 />
            Cleanup candidates
          </div>
          <button
            className="linkBtn"
            onClick={review}
            disabled={locked || reviewLocked || !selected.size}
          >
            Review selection <ArrowRight size={14} />
          </button>
        </header>
        <CandidateList key={p.path + (focusedArtifact ?? "")} candidates={p.candidates} initialQuery={focusedArtifact ?? ""}>
          {(c) => (
            <div className="candidate" key={c.path}>
              <div className="candidateTitle">
                <span className="folderIcon">
                  <Folder size={18} />
                </span>
                <div className="rowIdentity">
                  <strong>{basename(c.path)}</strong>
                  <small>{displayPath(c.path)}</small>
                </div>
                <span className="number">
                  {bytes(c.logical_bytes)}
                  {!c.size_complete && " observed"}
                </span>
              </div>
              <div className="candidateInfo">
                <RiskLabel
                  risk={protectedNow ? "protected" : c.classification}
                />
                <span>
                  {c.ecosystem} · {c.category}
                </span>
              </div>
              <p>{c.reason}</p>
              {c.evidence && !c.reason.includes(c.evidence) && (
                <p>
                  <b>Observed evidence</b> {c.evidence}
                </p>
              )}
              <p>
                <b>Rebuild</b> {c.rebuild}
              </p>
              <div className="candidateBottom">
                <span title={costs[c.cost]}>Rebuild cost · {c.cost}</span>
                <button
                  aria-pressed={selected.has(c.path)}
                  disabled={
                    locked || reviewLocked ||
                    protectedNow ||
                    !c.size_complete ||
                    c.classification === "protected"
                  }
                  onClick={() => toggle(c.path)}
                >
                  {selected.has(c.path) ? (
                    <Check size={14} />
                  ) : (
                    <SlidersHorizontal size={14} />
                  )}{" "}
                  {selected.has(c.path) ? "Selected" : "Select for review"}
                </button>
                <details className="locationMenu candidateMenu">
                  <summary aria-label={"Actions for " + basename(c.path)}><Ellipsis size={17} /></summary>
                  <div>
                    <button onClick={() => openFolder(c.path)}><FolderOpen size={14} /> Open artifact folder</button>
                    <button onClick={() => copyPath(c.path)}><Copy size={14} /> Copy path</button>
                    <button onClick={() => exclude(c.path)} disabled={locked || reviewLocked}>Exclude this folder</button>
                  </div>
                </details>
              </div>
            </div>
          )}
        </CandidateList>
        {!p.candidates.length && (
          <Empty Icon={LockKeyhole} title="No recognized candidates">
            This project has no measured artifact directories.
          </Empty>
        )}
      </section>
    </>
  );
}
