import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Archive, ClipboardCheck, ScanLine } from "lucide-react";
import mark from "../src-tauri/icons/mark.svg";
import { basename, bytes } from "./model";
import { locationPath as displayPath } from "./scan-model";
import "./managed-qualification.css";

type Action = "quarantine" | "restore" | "remove";
type Item = {
  id: number;
  original: string;
  vault: string;
  identity: string;
  producer: string;
  refusal?: string;
  sha256: string;
  state: string;
  logicalBytes: number;
  allocatedBytes: number;
  actions: Action[];
  steps: [string, string][];
  observations: { action: Action; freeBefore: number; freeAfter: number }[];
};

type Status = {
  running: boolean;
  cancelled: boolean;
  error?: string;
  update?: { action: Action; id: number; state: string; completed: number; refused: number; failed: number;
    remaining: number; logicalBytes: number; elapsedMs: number; measurementAvailable?: boolean };
};

const labels: Record<Action, string> = {
  quarantine: "Quarantine",
  restore: "Restore",
  remove: "Permanently remove",
};

const consequences: Record<Action, string> = {
  quarantine: "Moves each selected file into the verified vault on the same NTFS volume. Its allocation generally stays in use.",
  restore: "Returns each selected file to its original location. An occupied destination keeps the file in quarantine.",
  remove: "Permanently removes each selected vault file. This operation cannot be undone.",
};

const stateLabel = (state: string) => {
  if (state === "removed") return "Permanently removed";
  const words = state.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
};

export function ManagedWorkbench() {
  const [theme, setTheme] = useState("dark");
  const [screen, setScreen] = useState<"scan" | "recovery">("scan");
  const [items, setItems] = useState<Item[] | null>(null);
  const [selection, setSelection] = useState<number[]>([]);
  const [scanned, setScanned] = useState(false);
  const [review, setReview] = useState<{ action: Action; token: string; items: Item[] } | null>(null);
  const reviewPanel = useRef<HTMLElement>(null);
  const [monitor, setMonitor] = useState(false);
  const [pending, setPending] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");

  useEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);
  useLayoutEffect(() => {
    if (!review) return;
    reviewPanel.current?.focus({ preventScroll: true });
    reviewPanel.current?.scrollIntoView({ block: "start" });
  }, [review]);
  useEffect(() => {
    if (!monitor) return;
    let alive = true;
    let timer = 0;
    async function refresh() {
      try {
        const current = await invoke<Status>("managed_status");
        if (!alive) return;
        setStatus(current);
        if (current.running) {
          timer = window.setTimeout(refresh, 160);
        } else {
          const rows = await invoke<Item[]>("managed_open");
          if (!alive) return;
          setItems(rows);
          setError(current.error ?? "");
          setMonitor(false);
        }
      } catch (reason) {
        if (alive) {
          setError(String(reason));
          setMonitor(false);
        }
      }
    }
    void refresh();
    return () => { alive = false; window.clearTimeout(timer); };
  }, [monitor]);

  async function perform(task: () => Promise<void>) {
    setPending(true);
    setError("");
    try { await task(); }
    catch (reason) { setError(String(reason)); }
    finally { setPending(false); }
  }

  function navigate(next: "scan" | "recovery") {
    setScreen(next);
    setSelection([]);
    setReview(null);
    setError("");
  }

  const busy = pending || monitor;
  const available = screen === "scan" ? items : items?.filter(item => item.state !== "available");
  const selected = available?.filter(item => selection.includes(item.id)) ?? [];
  const update = status?.update;

  return <div className="shell managedShell">
    <aside className="rail">
      <div className="brand"><img src={mark} alt="" /><div><strong>StackRinse</strong><small>Windows qualification</small></div></div>
      <nav aria-label="Managed workbench">
        <button aria-current={screen === "scan" ? "page" : undefined} onClick={() => navigate("scan")}><ScanLine size={16} /> Managed scan</button>
        <button aria-current={screen === "recovery" ? "page" : undefined} onClick={() => navigate("recovery")}><Archive size={16} /> Recovery Center</button>
      </nav>
    </aside>
    <div className="workbench">
      <header className="topbar">
        <span>Disposable NTFS workspace</span>
        <button className="linkBtn" onClick={() => setTheme(theme === "dark" ? "light" : "dark")}>{theme === "dark" ? "Light theme" : "Dark theme"}</button>
      </header>
      <main className="managedContent">
        <div className="pageHead">
          <div><h1>{screen === "scan" ? "Managed artifacts" : "Recovery Center"}</h1>
            <p>{screen === "scan" ? "Inspect reproducible CPython 3.12 checked-hash bytecode in registered development projects." : "Inspect committed outcomes and prepare a separate restoration or removal review."}</p>
          </div>
          {screen === "scan" && <button className="primary" disabled={busy} onClick={() => void perform(async () => {
            if (items === null) setItems(await invoke<Item[]>("managed_open"));
            else {
              setReview(null);
              setSelection([]);
              setScanned(false);
              setItems(await invoke<Item[]>("managed_scan"));
              setScanned(true);
            }
          })}>{items === null ? "Open registered workspace" : "Scan managed artifacts"}</button>}
        </div>
        {!!error && <p role="alert" className="prefHint">{error}</p>}
        {status && <section className="panel managedPanel" aria-label="Operation progress">
          <h2>Operation progress</h2>
          <p role="status">{monitor ? "Operation running" : status.cancelled ? "Cancellation requested" : "Operation ended"}
            {update ? ` · ${labels[update.action]} · Sample ${update.id + 1} · ${stateLabel(update.state)}` : ""}</p>
          {update && <p>{update.completed} completed · {update.refused} refused · {update.failed} failed · {update.remaining} remaining · {bytes(update.logicalBytes)} logical · {update.elapsedMs} ms</p>}
          {update?.measurementAvailable === false && <p>Volume free-space observation unavailable.</p>}
          {monitor && <button onClick={() => void invoke("managed_cancel").catch(reason => setError(String(reason)))}>Cancel pending items</button>}
        </section>}
        {review && <section className="panel managedPanel" aria-label="Confirm operation" tabIndex={-1} ref={reviewPanel}>
          <h2><ClipboardCheck size={16} /> {labels[review.action]} review</h2>
          <p>{consequences[review.action]}</p>
          <ul>{review.items.map(item => <li key={item.id}>
            <code>{displayPath(review.action === "quarantine" ? item.original : item.vault)}</code>
            {review.action === "restore" && <> → <code>{displayPath(item.original)}</code></>}
            <span> · {bytes(item.logicalBytes)} logical · {bytes(item.allocatedBytes)} allocated at registration</span>
          </li>)}</ul>
          <div className="managedActions">
            <button className={review.action === "remove" ? "managedIrreversible" : "primary"} disabled={busy} onClick={() => void perform(async () => {
              await invoke("managed_execute", { token: review.token });
              setReview(null);
              setSelection([]);
              setScanned(false);
              setStatus({ running: true, cancelled: false });
              setMonitor(true);
            })}>Confirm {labels[review.action].toLowerCase()}</button>
            <button disabled={busy} onClick={() => setReview(null)}>Back to selection</button>
          </div>
        </section>}
        {available && <section className="panel managedPanel" aria-label={screen === "scan" ? "Discovered artifacts" : "Operation records"}>
          <h2>{screen === "scan" ? "Enrolled project files" : "Operation records"}</h2>
          {!available.length && <p>No committed operations.</p>}
          {available.map(item => <article className="managedItem" key={item.id} data-id={item.id} data-state={item.state}>
            <label>
              <input type="checkbox" disabled={busy || !item.actions.length || screen === "scan" && !scanned}
                checked={selection.includes(item.id)} onChange={event => {
                  setReview(null);
                  setSelection(current => event.target.checked ? [...current, item.id] : current.filter(id => id !== item.id));
                }} />
              <strong>Sample {item.id + 1} · {basename(item.original)}</strong>
            </label>
            <span className="pill">{stateLabel(item.state)}</span>
            <p>{bytes(item.logicalBytes)} logical · {bytes(item.allocatedBytes)} allocated at registration</p>
            {item.refusal && <p className="prefHint">{item.refusal}</p>}
            <details>
              <summary>Evidence and locations</summary>
              <dl className="recoveryPaths">
                <div><dt>Original</dt><dd>{displayPath(item.original)}</dd></div>
                <div><dt>Vault location</dt><dd>{displayPath(item.vault)}</dd></div>
                <div><dt>Artifact identity</dt><dd className="mono">{item.identity}</dd></div>
                <div><dt>SHA-256</dt><dd className="mono">{item.sha256}</dd></div>
                <div><dt>Regeneration</dt><dd>{item.producer}. Python can recreate this bytecode from the adjacent source.</dd></div>
              </dl>
              {!!item.steps.length && <ol aria-label="Recorded operation steps">{item.steps.map(([state, detail], index) =>
                <li key={index}><strong>{stateLabel(state)}</strong> · {detail}</li>)}</ol>}
              {!!item.observations.length && <ul aria-label="Volume free-space observations">{item.observations.map((value, index) =>
                <li key={index}>{labels[value.action]} · {bytes(value.freeBefore)} → {bytes(value.freeAfter)} volume free space
                  · {value.freeAfter - value.freeBefore >= 0 ? "+" : "−"}{bytes(Math.abs(value.freeAfter - value.freeBefore))} observed change</li>)}</ul>}
            </details>
          </article>)}
          <div className="managedActions">
            {(screen === "scan" ? ["quarantine"] as const : ["restore", "remove"] as const).map(action =>
              <button className="primary" key={action} disabled={busy || !selected.length || !selected.every(item => item.actions.includes(action))}
                onClick={() => void perform(async () => {
                  setReview({ action, ...await invoke<{ token: string; items: Item[] }>("managed_plan", { action, selection }) });
                })}>Review {labels[action].toLowerCase()}</button>)}
          </div>
        </section>}
      </main>
    </div>
  </div>;
}
