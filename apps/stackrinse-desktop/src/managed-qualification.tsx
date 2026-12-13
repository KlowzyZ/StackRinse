import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Archive, ScanLine } from "lucide-react";
import mark from "../src-tauri/icons/mark.svg";
import { basename, bytes } from "./model";
import { locationPath as displayPath } from "./scan-model";
import { ManagedConfirmation, type ManagedAction } from "./managed-confirmation";
import "./managed-qualification.css";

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
  actions: ManagedAction[];
  steps: [string, string][];
  observations: { action: ManagedAction; freeBefore: number; freeAfter: number }[];
};

type Status = {
  running: boolean;
  cancelled: boolean;
  error?: string;
  update?: { action: ManagedAction; id: number; state: string; completed: number; refused: number; failed: number;
    remaining: number; logicalBytes: number; elapsedMs: number; measurementAvailable?: boolean };
};

const labels: Record<ManagedAction, string> = {
  quarantine: "Quarantine",
  restore: "Restore",
  remove: "Permanently remove",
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
  const [review, setReview] = useState<{ action: ManagedAction; token: string; items: Item[]; opener: HTMLButtonElement } | null>(null);
  const [monitor, setMonitor] = useState(false);
  const [pending, setPending] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");

  useEffect(() => { document.documentElement.dataset.theme = theme; }, [theme]);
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
        <button disabled={pending} aria-current={screen === "scan" ? "page" : undefined} onClick={() => navigate("scan")}><ScanLine size={16} /> Managed scan</button>
        <button disabled={pending} aria-current={screen === "recovery" ? "page" : undefined} onClick={() => navigate("recovery")}><Archive size={16} /> Recovery Center</button>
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
        {review && <ManagedConfirmation action={review.action} items={review.items} opener={review.opener}
          disabled={busy} cancel={() => {
            setReview(null);
            void invoke("managed_discard", { token: review.token }).catch(reason => setError(String(reason)));
          }} confirm={() => {
            setReview(null);
            void perform(async () => {
              await invoke("managed_execute", { token: review.token });
              setSelection([]);
              setScanned(false);
              setStatus({ running: true, cancelled: false });
              setMonitor(true);
            });
          }} />}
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
                onClick={({ currentTarget: opener }) => void perform(async () => {
                  const plan = await invoke<{ token: string; items: Item[] }>("managed_plan", { action, selection });
                  setReview({ ...plan, action, opener });
                })}>{action === "remove" ? "Review permanent removal" : `Review ${labels[action].toLowerCase()}`}</button>)}
          </div>
        </section>}
      </main>
    </div>
  </div>;
}
