import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Archive, CircleAlert, LockKeyhole, RefreshCw } from "lucide-react";
import { basename, bytes } from "./model";
import { Empty } from "./shared";

const labels = {
  authorized: "Review recorded",
  refused: "Quarantine refused",
  move_intent: "Quarantine intent recorded",
  failed: "Quarantine failed",
  quarantined: "Recorded in quarantine",
  interrupted: "Interrupted before movement",
  restore_intent: "Restore intent recorded",
  restore_refused: "Restore refused",
  restore_failed: "Restore failed",
  restore_interrupted: "Restore interrupted before movement",
  restored: "Recorded as restored",
  ambiguous: "Location uncertain",
} as const;

type State = keyof typeof labels;
export type Journal = {
  items: {
    operation: string;
    original: string;
    destination: string;
    artifactIdentity?: string;
    detectionEvidence?: string;
    logicalBytes: number;
    recordedAtMs: number;
    state: State;
    events: { sequence: number; state: State; detail: string }[];
  }[];
  totalItems: number;
  quarantinedBytes: number;
  restoredBytes: number;
  attention: number;
};

const recordedInVault = new Set<State>(["quarantined", "restore_refused", "restore_failed", "restore_interrupted"]);

const inspectionNote: Partial<Record<State, string>> = {
  authorized: "The record has no committed movement intent.",
  move_intent: "The latest entry records quarantine intent. Inspect both recorded locations and preserve any files you find.",
  restore_intent: "The latest entry records restoration intent. Inspect both recorded locations and preserve any files you find.",
  ambiguous: "The recorded evidence cannot establish where the item is. Preserve both locations for inspection.",
  restore_refused: "A restore attempt was refused. Read the event details and preserve any file at the original location.",
  restore_failed: "Restoration failed. Review the event details before doing anything at either location.",
  restore_interrupted: "Restoration was interrupted. Review both locations before another operation is considered.",
};

export function RecoveryCenter({ native, managedQualification = false }: { native: boolean; managedQualification?: boolean }) {
  const [journal, setJournal] = useState<Journal | null>(null);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  const [loading, setLoading] = useState(native);
  useEffect(() => {
    if (!native) return;
    let current = true;
    invoke<Journal>("recovery_journal")
      .then((value) => { if (current) setJournal(value); })
      .catch((reason) => { if (current) setError(String(reason)); })
      .finally(() => { if (current) setLoading(false); });
    return () => { current = false; };
  }, [native, revision]);

  return <section className="panel recovery" aria-label="Recovery journal">
    <header className="sectionHead">
      <div><Archive /> Operation journal</div>
      <span className="pill"><LockKeyhole size={12} /> Read-only</span>
    </header>
    {!native ? <Empty Icon={Archive} title="Open the desktop app">The recovery journal stays on this device.</Empty>
      : loading ? <p className="prefHint" role="status">Reading the recovery journal…</p>
      : error ? <div className="prefRow">
        <span role="alert"><CircleAlert size={14} /> {error}</span>
        <button onClick={() => { setError(""); setLoading(true); setRevision((value) => value + 1); }}>
          <RefreshCw size={14} /> Retry reading
        </button>
      </div>
      : !journal?.totalItems ? <Empty Icon={Archive} title="No recovery operations">
        {managedQualification ? "Managed records appear in the qualification panel below." : "This workspace has no recorded quarantine or restore operations. Cleanup and restoration are unavailable in this build."}
      </Empty>
      : <>
        <dl className="recoveryTotals">
          <div><dt>Recorded in quarantine · logical</dt><dd>{bytes(journal.quarantinedBytes)}</dd></div>
          <div><dt>Recorded as restored · logical</dt><dd>{bytes(journal.restoredBytes)}</dd></div>
          <div><dt>Needs inspection</dt><dd>{journal.attention.toLocaleString()}</dd></div>
        </dl>
        <p className="prefHint">Locations and logical sizes reflect the journal. StackRinse has not inspected those locations during this review. Quarantine on the same volume generally leaves allocated storage in use.</p>
        {journal.items.length < journal.totalItems && <p className="prefHint">Showing {journal.items.length} of {journal.totalItems} operations.</p>}
        {journal.items.map((item) => (
          <details className="historyDisclosure recoveryItem" key={item.operation}>
            <summary>
              <span>{basename(item.original)} · {labels[item.state]}</span>
              <strong className="mono">{bytes(item.logicalBytes)}</strong>
            </summary>
            <dl className="recoveryPaths">
              <div><dt>Original location</dt><dd>{item.original}</dd></div>
              <div><dt>Quarantine destination</dt><dd>{item.destination}</dd></div>
              <div><dt>Last recorded location</dt><dd>{recordedInVault.has(item.state) ? item.destination :
                ["restored", "interrupted"].includes(item.state) ? item.original : "Unverified"}</dd></div>
              <div><dt>Record created</dt><dd>{new Date(item.recordedAtMs).toLocaleString()}</dd></div>
              {item.artifactIdentity && <div><dt>Recorded artifact identity</dt><dd className="mono">{item.artifactIdentity}</dd></div>}
              {item.detectionEvidence && <div><dt>Recorded detection evidence</dt><dd>{item.detectionEvidence}</dd></div>}
              <div><dt>Restoration review</dt><dd>{recordedInVault.has(item.state) ?
                "The record places this item in quarantine. Restoration requires fresh verification of both locations." :
                "The latest record does not establish a verified restoration candidate."}</dd></div>
              <div><dt>Storage evidence</dt><dd>Allocation and free-space change were not recorded.</dd></div>
            </dl>
            <div className="recoveryPaths"><strong>Recorded operation steps</strong></div>
            <ol aria-label="Recorded operation steps">{item.events.map((event) => (
              <li key={event.sequence}><strong>{labels[event.state]}</strong> · {event.detail}</li>
            ))}</ol>
            {inspectionNote[item.state] && <p className="prefHint">{inspectionNote[item.state]}</p>}
          </details>
        ))}
      </>}
  </section>;
}
