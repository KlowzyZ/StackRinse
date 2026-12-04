import { HardDrive, ArrowRight } from "lucide-react";
import { useMemo } from "react";
import { bytes, type Report } from "./model";
import { driveKind, locationPath, type VolumeInventory } from "./scan-model";
import type { ChartFilter } from "./projects";

export function observeFreeSpaceChanges(previous: VolumeInventory | null, current: VolumeInventory) {
  const changes = new Map<string, number>();
  if (!previous?.supported || !current.supported) return changes;
  const readings = new Map(previous.volumes.filter((volume) => volume.selection)
    .map((volume) => [volume.selection!.id, volume.free]));
  for (const volume of current.volumes) {
    if (!volume.selection || volume.free === null) continue;
    const prior = readings.get(volume.selection.id);
    if (prior != null && prior !== volume.free) changes.set(volume.selection.id, volume.free - prior);
  }
  return changes;
}

export function DriveOverview({ inventory, changes, report, explore, openStorage }: {
  inventory: VolumeInventory;
  changes: Map<string, number>;
  report: Report | null;
  explore: (filter: ChartFilter) => void;
  openStorage: (root: string) => void;
}) {
  const observed = useMemo(() => {
    const totals = new Map<string, number>();
    for (const p of report?.projects ?? []) {
      const root = locationPath(p.path, report?.scope).replace(/^\\\\\?\\/, "").slice(0, 3).toUpperCase();
      totals.set(root, (totals.get(root) ?? 0) + p.logical_bytes);
    }
    return totals;
  }, [report]);
  const local = inventory.volumes.filter((v) => v.selection);
  if (!local.length) return null;
  return <section className="panel driveOverview">
    <header className="sectionHead"><div><HardDrive /> Drive capacity</div><span className="eyelabel">Reported by Windows</span></header>
    <ul className="locationList">
      {local.map((v) => {
        const used = v.total !== null && v.free !== null && v.free <= v.total ? v.total - v.free : null;
        const change = v.selection ? changes.get(v.selection.id) : undefined;
        const kind = report?.scope?.kind;
        const changedVolume = kind && "volumes" in kind &&
          !kind.volumes.some((selection) => selection.root === v.root && selection.id === v.selection?.id);
        const logical = changedVolume ? undefined : observed.get(v.root.toUpperCase());
        return <li className="driveRow" key={v.root}>
          <div className="driveIdentity"><HardDrive size={18} /><span><strong>{v.label || "Local volume"} <code>{v.root}</code></strong><small>{driveKind[v.kind]}{v.filesystem ? " · " + v.filesystem : ""}</small></span></div>
          <div className="driveMeter">
            {used !== null && v.total !== null && v.total > 0
              ? <><progress aria-label={"Used space on " + v.root} value={used} max={v.total} /><small>{bytes(used)} used · {bytes(v.total)} capacity</small></>
              : <small>Capacity unavailable</small>}
          </div>
          <span>{v.available === null ? "Availability unknown" : bytes(v.available) + " available"}</span>
          {change !== undefined && <small className="driveAliases">
            {change > 0 ? "+" : "−"}{bytes(Math.abs(change))} volume free space since the last reading · includes other activity
          </small>}
          {logical !== undefined && <button className="linkBtn driveArtifactLink" onClick={() => explore({ field: "drive", value: v.root })}>
            {bytes(logical)} observed logical artifacts <ArrowRight size={14} />
          </button>}
          <button className="linkBtn driveArtifactLink" onClick={() => openStorage(v.root)}>
            Browse developer storage on {v.root} <ArrowRight size={14} />
          </button>
        </li>;
      })}
    </ul>
    <p className="prefHint">Drive capacity includes storage outside the scan. Logical artifact sizes measure file lengths and cannot predict recovered space.</p>
  </section>;
}
