import { ArrowRight, Clock3 } from "lucide-react";
import { compatibleScans, formatScanDate, signedBytes, type HistoryEntry } from "./history-api";
import { bytes } from "./model";

export function SavedOverview({
  entries,
  open,
}: {
  entries: HistoryEntry[];
  open: () => void;
}) {
  const latest = entries[0];
  if (!latest) return null;
  const before = compatibleScans(entries, latest)[0];
  return (
    <section className="panel savedOverview" aria-label="Latest saved scan">
      <Clock3 size={18} aria-hidden="true" />
      <div>
        <h2>Latest saved scan</h2>
        <p>
          {formatScanDate(latest.completed_at_ms)} ·{" "}
          {latest.complete ? "Complete" : "Incomplete"}
        </p>
      </div>
      <div className="savedOverviewAmount">
        <strong>{bytes(latest.totals.logical_bytes)}</strong>
        <span>
          {before
            ? signedBytes(
                latest.totals.logical_bytes - before.totals.logical_bytes,
              ) + " logical change since prior comparable scan"
            : "Observed logical size"}
        </span>
      </div>
      <button className="linkBtn" onClick={open}>
        View history <ArrowRight size={14} />
      </button>
    </section>
  );
}

