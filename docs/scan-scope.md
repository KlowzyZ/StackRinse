# Scan scope

Open **New scan**, choose locations, review the scope, and select **Start scan**.

| Mode | Scope |
| --- | --- |
| Scan Folders | One or more explicit folders. Add, replace, remove, clear, or open them from the selection. Saving a workspace is optional. Uncheck **Keep in recent locations and history** for a one-time inventory. |
| Scan Drives | One or more eligible local Windows volumes. Removable volumes require explicit selection. Network, optical, protected, and unavailable volumes cannot be selected. |
| Scan All Drives | Starts with eligible fixed local volumes in the selection. You can uncheck any drive. StackRinse waits for **Start scan**. |
| Saved Workspaces | The union of folders in one or more named workspaces. Duplicate and overlapping roots count once. |
| Rescan project | Measures the selected current project as a separate inventory without adding a history snapshot. |

**Recent locations** restores a previous selection for review. Global exclusions and protected project preferences apply in every mode. Removing a location or workspace only changes StackRinse state.

## Windows volume discovery

Win32 supplies the drive class, volume GUID, filesystem serial, label, filesystem name, capacity and mount aliases. Capacity reported by Windows may reflect quotas. Fixed and removable volumes are probed on a background thread. Optical and network devices are classified without enumerating their contents. Aliases to a known volume collapse to one selectable row. Folder-only mounts and volumes without a drive letter are outside the set of independent scan targets in this alpha.

All-drive eligibility requires verified Windows system-volume or data-partition information. Known service and recovery partitions are refused. An accessible local volume with unverified partition type may still be explicitly selectable in **Scan Drives**. Windows volume GUID and serial must match at scan start. The scanner uses the GUID path so a reassigned drive letter cannot redirect traversal. Drive discovery currently supports Windows. Folder scans continue on Linux and macOS.

## Traversal

The scanner looks for supported project manifests and generated artifact evidence. It skips operating system locations, recovery folders, the Recycle Bin, System Volume Information, and Git metadata. Drive scans also skip AppData, Local Settings and common global toolchain and package stores. Select a specific folder to inspect workspaces under those names. Junctions, mount points, symbolic links and cloud placeholders are excluded. The scanner checks Windows volume paths and holds directory handles during inspection. Unix traversal skips entries whose device differs from the selected root.

Access errors produce warnings and leave accessible siblings visible. Excluded discovery directories count as policy skips. A candidate with an incomplete measurement stays protected. Directory counts reflect discovery. Logical byte counts reflect observed artifact lengths and cannot estimate safe physical space recovery. An entire drive scope still reports only recognized artifacts.

Cancellation is cooperative and may wait for a filesystem call. Cancelled inventories remain inspectable and cannot authorize review or enter history. The explicit scope defines the workload in this milestone. All modes share the safety boundaries.
