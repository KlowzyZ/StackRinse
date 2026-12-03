export type Mode = "folders" | "drives" | "all_drives" | "workspaces";
export interface Workspace {
  id: number;
  name: string;
  folders: string[];
}
export interface VolumeSelection {
  root: string;
  id: string;
}
export type ScopeKind =
  | { mode: "folders" | "project" }
  | { mode: "workspaces"; ids: number[] }
  | { mode: "drives" | "all_drives"; volumes: VolumeSelection[] };
export interface ScanRequest {
  remember?: boolean;
  roots: string[];
  kind: ScopeKind;
}
export interface RecentScan extends ScanRequest {
  label: string;
}
export interface ScanScope {
  kind: ScopeKind;
  roots: string[];
  exclusions: string[];
  protected_projects: string[];
  traversal_policy_version: number;
}
export interface Volume {
  root: string;
  aliases: string[];
  kind: "fixed" | "removable" | "network" | "optical" | "ram_disk" | "unknown";
  selection: VolumeSelection | null;
  autoEligible: boolean;
  label: string | null;
  filesystem: string | null;
  total: number | null;
  free: number | null;
  available: number | null;
  status: string;
}
export interface VolumeInventory {
  supported: boolean;
  volumes: Volume[];
}
export interface Progress {
  directories: number;
  projects: number;
  candidates: number;
  logicalBytes: number;
  skipped: number;
  warnings: number;
  activeRoot: string;
  activeDirectory: string;
  elapsedMs: number;
}
export const modeName: Record<ScopeKind["mode"], string> = {
  folders: "Folders",
  drives: "Drives",
  all_drives: "All drives",
  workspaces: "Workspaces",
  project: "Project",
};
export const driveKind: Record<Volume["kind"], string> = {
  fixed: "Fixed disk",
  removable: "Removable",
  network: "Network",
  optical: "Optical",
  ram_disk: "RAM disk",
  unknown: "Unknown type",
};

export function locationPath(path: string, scope?: ScanScope) {
  const kind = scope?.kind;
  if (kind?.mode !== "drives" && kind?.mode !== "all_drives") return path.replace(/^\\\\\?\\(?=[a-z]:)/i, "");
  for (const drive of kind.volumes) {
    const root = drive.id.slice(0, drive.id.lastIndexOf(":"));
    if (root && path.toLowerCase().startsWith(root.toLowerCase())) {
      return drive.root + path.slice(root.length);
    }
  }
  return path;
}
