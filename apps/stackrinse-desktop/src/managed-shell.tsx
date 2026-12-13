import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Archive } from "lucide-react";
import { bytes } from "./model";
import { locationPath } from "./scan-model";
import { ManagedConfirmation, type ManagedAction } from "./managed-confirmation";

type Item = {
  original: string;
  vault: string;
  state: string;
  producer: string;
  refusal?: string;
  logicalBytes: number;
  allocatedBytes: number;
  actions: ManagedAction[];
  steps: [string, string][];
  observations: { action: ManagedAction; freeBefore: number; freeAfter: number }[];
};
type Preview = { token: string; items: Item[] };
type Review = Preview & { action: ManagedAction; candidate: string | null; opener: HTMLButtonElement };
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
  const [review, setReview] = useState<Review | null>(null);
  const [running, setRunning] = useState(false);
  const [working, setWorking] = useState(false);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");
  const context = useRef({ screen, candidate });
  context.current = { screen, candidate };
  const busy = running || working;
  const reviewing = review && ((screen === "Recovery Center" && review.action !== "quarantine")
    || (screen === "Cleanup review" && review.action === "quarantine" && candidate === review.candidate));

  useEffect(() => { onBusy(busy); }, [busy, onBusy]);
  useEffect(() => {
    if (review && !reviewing) {
      void invoke("managed_discard", { token: review.token }).catch(err => setError(String(err)));
      setReview(null);
    }
  }, [review, reviewing]);
  useEffect(() => {
    setError("");
  }, [screen, candidate]);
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

  async function request(action: ManagedAction, opener: HTMLButtonElement) {
    const scope = context.current;
    setWorking(true);
    setReview(null);
    setError("");
    try {
      const result = await invoke<Preview>("managed_shell_review", {
        request: action === "quarantine" ? { action, candidate } : { action },
      });
      if (scope.screen !== context.current.screen || scope.candidate !== context.current.candidate) {
        await invoke("managed_discard", { token: result.token });
        return;
      }
      setReview({ ...result, action, candidate, opener });
    } catch (err) { setError(String(err)); }
    finally { setWorking(false); }
  }

  async function confirm(token: string) {
    setWorking(true);
    setReview(null);
    setStatus(null);
    try {
      await invoke("managed_execute", { token });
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
    {screen === "Cleanup review" && <div className="prefRow">
      <span>{candidate ? "Check the selected cache for an individually reproducible bytecode file." : "Choose one Python cache from a fresh folder scan."}</span>
      {candidate && <button disabled={busy || disabled} onClick={event => void request("quarantine", event.currentTarget)}>Enroll and review quarantine</button>}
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
        <ol>{item.steps.map(([state, detail], index) => <li key={index}>{state.replaceAll("_", " ")} · {detail}</li>)}</ol>
        {item.actions.includes("restore") && <button disabled={busy || disabled} onClick={event => void request("restore", event.currentTarget)}>Review restore</button>}
        {item.actions.includes("remove") && <button disabled={busy || disabled} onClick={event => void request("remove", event.currentTarget)}>Review permanent removal</button>}
      </details>)}
    </>}
    {reviewing && <ManagedConfirmation action={review.action} items={review.items} opener={review.opener}
      disabled={busy || disabled} confirm={() => void confirm(review.token)} cancel={() => {
        setReview(null);
        void invoke("managed_discard", { token: review.token }).catch(err => setError(String(err)));
      }} />}
  </section>;
}
