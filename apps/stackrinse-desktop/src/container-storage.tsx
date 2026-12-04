import { Box, RefreshCw } from "lucide-react";
import { bytes } from "./model";

export interface ContainerReport {
  endpoint: string;
  image_layers_bytes: number | null;
  image_count: number;
  running_count: number;
  stopped_count: number;
  other_count: number;
  volume_count: number;
  build_cache_count: number;
  images: { label: string; logical_bytes: number | null; shared_bytes: number | null }[];
  containers: { label: string; state: string; writable_bytes: number | null }[];
  volumes: { label: string; driver: string; anonymous_marker: boolean; reported_bytes: number | null }[];
  build_cache: { kind: string; reported_bytes: number | null; shared: boolean | null; in_use: boolean | null }[];
}

const measured = (size: number | null) => size === null ? "Unreported" : bytes(size);

type Row = { label: string; evidence: string; bytes: number | null };
function Inventory({ title, rows, count, details, open = false }: {
  title: string; rows: Row[]; count: number; details: string; open?: boolean;
}) {
  return <details className="historyDisclosure" open={open}>
    <summary>{title} <span className="muted">· {count.toLocaleString()}</span></summary>
    <p>{details}</p>
    {rows.length ? <ul className="containerRows">
      {rows.map((row, index) => <li key={row.label + index}>
        <div><strong>{row.label}</strong><small>{row.evidence}</small></div>
        <b className="mono">{measured(row.bytes)}</b>
      </li>)}
    </ul> : <p>No entries reported.</p>}
    {count > rows.length && <p>Showing the {rows.length} largest reported records.</p>}
  </details>;
}

export function ContainerStorage({ report, busy, supported, start }: {
  report: ContainerReport | null; busy: boolean; supported: boolean; start: () => void;
}) {
  return <section className="panel containerStorage" aria-labelledby="container-storage-title">
    <header className="sectionHead">
      <div><Box /><h2 id="container-storage-title" tabIndex={-1}>Container storage</h2></div>
      {supported && <button className="linkBtn" disabled={busy} onClick={start}>
        <RefreshCw size={14} /> {report ? "Refresh Docker storage" : "Measure local Docker"}
      </button>}
    </header>
    {!supported ? <p className="prefHint">Available in the Linux desktop app with a supported local Docker Engine.</p>
      : !report ? <p className="prefHint">Request a read-only inventory from a supported local Docker socket. Docker must already be running.</p>
      : <>
        <div className="containerMetrics">
          <div><span className="eyelabel">Daemon-reported unique image layers</span><strong>{measured(report.image_layers_bytes)}</strong></div>
          <p>Image layers, container writes, BuildKit records, and persistent volumes use separate accounting. Host allocation is unmeasured.<small className="mono">{report.endpoint}</small></p>
        </div>
        <div className="containerDetails">
          <Inventory title="Images" open count={report.image_count} details="Per-image size can include layers shared with other images." rows={report.images.map((image) => ({
            label: image.label, evidence: "Shared layers · " + measured(image.shared_bytes), bytes: image.logical_bytes,
          }))} />
          <Inventory title="Container writable layers" count={report.running_count + report.stopped_count + report.other_count}
            details={report.running_count + " active · " + report.stopped_count + " stopped or created · " + report.other_count + " other. Writable sizes exclude image layers."}
            rows={report.containers.map((item) => ({ label: item.label, evidence: item.state, bytes: item.writable_bytes }))} />
          <Inventory title="Build cache records" count={report.build_cache_count}
            details="Records come from the connected Engine. External BuildKit builders have their own storage."
            rows={report.build_cache.map((item) => ({
              label: item.kind, evidence: (item.shared === null ? "Sharing unreported" : item.shared ? "Shared" : "Reported unshared") + (item.in_use === true ? " · In use" : ""), bytes: item.reported_bytes,
            }))} />
          <Inventory title="Persistent volumes" count={report.volume_count}
            details="Volumes may contain application data. Sizes are informational."
            rows={report.volumes.map((item) => ({
              label: item.label, evidence: (item.anonymous_marker ? "Daemon marked anonymous" : "Named / origin unverified") + " · " + item.driver, bytes: item.reported_bytes,
            }))} />
        </div>
      </>}
  </section>;
}
