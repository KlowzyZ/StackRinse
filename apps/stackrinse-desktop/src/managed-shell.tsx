import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Archive } from "lucide-react";
import { bytes } from "./model";
import { locationPath } from "./scan-model";

type Action = "quarantine" | "restore" | "remove";
type Item = {
  original: string;
  vault: string;
  state: string;
  producer: string;
  refusal?: string;
  logicalBytes: number;
  allocatedBytes: number;
  actions: Action[];
  removalAfterMs?: number;
  steps: [string, string][];
  observations: { action: Action; freeBefore: number; freeAfter: number }[];
};
type Review = { token: string; items: [Item] };
type Status = { running: boolean; cancelled: boolean; error?: string; update?: {
  state: string; completed: number; refused: number; failed: number; remaining: number; logicalBytes: number;
} };

export function ManagedShell({ screen, candidate, disabled, onDispatch, onBusy }: {
  screen: "Cleanup review" | "Recovery Center" | null;
  candidate: string | null;
  disabled: boolean;
  onDispatch: () => void;
  onBusy: (value: boolean) => void;
}) {
  const [records, setRecords] = useState<Item[] | null>(null);
  const [revision, setRevision] = useState(0);
  const [review, setReview] = useState<(Review & { action: Action; candidate: string | null }) | null>(null);
  const [running, setRunning] = useState(false);
  const [working, setWorking] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");
  const [irreversible, setIrreversible] = useState("");
  const confirmation = useRef<HTMLElement>(null);
  const context = useRef({ screen, candidate });
  context.current = { screen, candidate };
  const busy = running || working;
  const reviewing = review && ((screen === "Recovery Center" && review.action !== "quarantine")
    || (screen === "Cleanup review" && review.action === "quarantine" && candidate === review.candidate));

  useEffect(() => { onBusy(busy); }, [busy, onBusy]);
  useEffect(() => {
    if (review && !reviewing) {
      void invoke("managed_shell_discard", { token: review.token }).catch(err => setError(String(err)));
      setReview(null);
    }
  }, [review, reviewing]);
  useEffect(() => {
    setError("");
  }, [screen, candidate]);
  useEffect(() => { if (reviewing) confirmation.current?.focus(); }, [reviewing]);
  useEffect(() => {
    if (screen !== "Recovery Center" || running) return;
    let current = true;
    invoke<Item[]>("managed_shell_recovery")
      .then(items => { if (current) setRecords(items); })
      .catch(err => { if (current) setError(String(err)); });
    return () => { current = false; };
  }, [screen, running, revision]);
  useEffect(() => {
    if (!running) return;
    let live = true;
    let timer: number;
    async function poll() {
      try {
        const next = await invoke<Status>("managed_status");
        if (!live) return;
        setStatus(next);
        if (next.running) timer = window.setTimeout(poll, 160);
        else {
          setError(next.error ?? "");
          setRunning(false);
        }
      } catch (err) {
        if (live) {
          setError(String(err));
          // Preserve the cancellation control while status is temporarily unavailable.
          timer = window.setTimeout(poll, 500);
        }
      }
    }
    void poll();
    return () => { live = false; window.clearTimeout(timer); };
  }, [running]);

  async function request(action: Action) {
    const scope = context.current;
    setWorking(true);
    setIrreversible("");
    setReview(null);
    setError("");
    try {
      const result = await invoke<Review>("managed_shell_review", {
        request: action === "quarantine" ? { action, candidate } : { action },
      });
      if (scope.screen !== context.current.screen || scope.candidate !== context.current.candidate) {
        await invoke("managed_shell_discard", { token: result.token });
        return;
      }
      setReview({ ...result, action, candidate });
    } catch (err) { setError(String(err)); }
    finally { setWorking(false); }
  }

  async function confirm(token: string) {
    setWorking(true);
    setReview(null);
    setStatus(null);
    try {
      await invoke("managed_execute", { token, irreversibleConfirmation: irreversible });
      setRunning(true);
      onDispatch();
    } catch (err) { setError(String(err)); }
    finally { setWorking(false); }
  }

  if (!screen && !running) return null;
  return <section className="panel recovery" aria-label="Managed Python artifact">
    <header className="sectionHead"><div><Archive /> Managed Python artifact</div><span className="pill">Windows qualification</span></header>
    {error && <p className="prefHint" role="alert">{error}</p>}
    {(running || status?.update) && <div className="prefRow" role="status" aria-live="polite">
      <span>{running ? "Operation in progress" : status?.cancelled ? "Operation cancelled" : "Operation ended"}
        {status?.update && ` · ${status.update.state.replaceAll("_", " ")} · ${status.update.completed} completed · ${status.update.refused} refused · ${status.update.failed} failed · ${status.update.remaining} remaining · ${bytes(status.update.logicalBytes)} logical`}</span>
      {running && <button onClick={() => void invoke("managed_cancel").catch(err => setError(String(err)))}>Cancel pending operation</button>}
    </div>}
    {screen === "Cleanup review" && !reviewing && <div className="prefRow">
      <span>{candidate ? "Check the selected cache for an individually reproducible bytecode file." : "Choose one Python cache from a fresh folder scan."}</span>
      {candidate && <button disabled={busy || disabled} onClick={() => void request("quarantine")}>Enroll and review quarantine</button>}
    </div>}
    {screen === "Recovery Center" && !running && <>
      <div className="prefRow">
        <span>{records?.length ? "Managed operation records" : records ? "No managed operations" : "Reading managed operations…"}</span>
        <button disabled={busy || disabled} onClick={() => { setError(""); setRevision(n => n + 1); }}>Refresh managed records</button>
      </div>
      {records?.map(item => <details className="historyDisclosure recoveryItem" key={item.original} open>
        <summary>{item.state === "restored" ? "Managed artifact restored" : item.state === "quarantined" ? "Managed artifact in quarantine" : item.state === "removed" ? "Managed artifact permanently removed" : item.state.replaceAll("_", " ")}</summary>
        <dl className="recoveryPaths">
          <div><dt>Original location</dt><dd>{locationPath(item.original)}</dd></div>
          <div><dt>Vault location</dt><dd>{locationPath(item.vault)}</dd></div>
          <div><dt>Logical size</dt><dd>{bytes(item.logicalBytes)}</dd></div>
          {item.observations.map(event => <div key={event.action}><dt>Volume free space after {event.action}</dt><dd>{bytes(event.freeAfter)} · {event.freeAfter === event.freeBefore ? "No observed change" : `Before ${bytes(event.freeBefore)}`}</dd></div>)}
        </dl>
        {item.refusal && <p className="prefHint">{item.refusal}</p>}
        {item.removalAfterMs !== undefined && !item.actions.includes("remove") && <p className="prefHint">
          Retention ends {new Date(item.removalAfterMs).toLocaleString()}. Refresh the records before reviewing permanent removal.
        </p>}
        <ol>{item.steps.map(([state, detail], index) => <li key={index}>{state.replaceAll("_", " ")} · {detail}</li>)}</ol>
        {item.actions.includes("restore") && !reviewing && <button disabled={busy || disabled} onClick={() => void request("restore")}>Review managed restore</button>}
        {item.actions.includes("remove") && !reviewing && <button disabled={busy || disabled} onClick={() => void request("remove")}>Review permanent removal</button>}
      </details>)}
    </>}
    {reviewing && <section className="prefHint" aria-label="Confirm managed operation" tabIndex={-1} ref={confirmation}>
      <h3>{review.action === "quarantine" ? "Quarantine one bytecode file" : review.action === "restore" ? "Restore the quarantined bytecode file" : "Permanently remove the quarantined bytecode file"}</h3>
      <p>{review.action === "quarantine" ? "The file moves to a verified vault on the same volume. Quarantine generally keeps the allocation in use." : review.action === "restore" ? "The file returns to its original location. A conflict keeps it in the vault." : "This permanently deletes the verified file from the vault. You will lose the option to restore it."}</p>
      <dl className="recoveryPaths">
        <div><dt>Original location</dt><dd>{locationPath(review.items[0].original)}</dd></div>
        <div><dt>Vault location</dt><dd>{locationPath(review.items[0].vault)}</dd></div>
        <div><dt>Logical and allocated size</dt><dd>{bytes(review.items[0].logicalBytes)} logical · {bytes(review.items[0].allocatedBytes)} allocated at enrollment</dd></div>
        <div><dt>Producer evidence</dt><dd>{review.items[0].producer}</dd></div>
      </dl>
      {review.action === "remove" && <label>Type REMOVE to confirm permanent removal
        <input value={irreversible} onChange={event => setIrreversible(event.target.value)} autoComplete="off" />
      </label>}
      <div className="reviewActions">
        <button className="primary" disabled={busy || disabled || (review.action === "remove" && irreversible !== "REMOVE")} onClick={() => void confirm(review.token)}>{review.action === "quarantine" ? "Confirm managed quarantine" : review.action === "restore" ? "Confirm managed restore" : "Confirm permanent removal"}</button>
        <button onClick={() => {
          setReview(null);
          void invoke("managed_shell_discard", { token: review.token }).catch(err => setError(String(err)));
        }}>Back to review</button>
      </div>
    </section>}
  </section>;
}
