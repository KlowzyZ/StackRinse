# Changelog

## 0.4.0-beta.1

- Clean one or many confirmed folders through Recycle Bin or Trash. Delete Safe selections permanently with a separate explicit action.
- Check folder and project identity, contents, exclusions and Git again for each item. Keep legacy vault names and registered Windows vault identities excluded.
- Filter by artifact size, manifest age, technology and risk. Review matching Safe items together and inspect progress, cancellations and results.
- Refresh the scan after cleanup. Keep a local activity log separate from saved inventories and distinguish recycled logical bytes from measured free space.
- Detect additional JavaScript package managers, Vite, Turbo, Flutter, Android, Unity and Unreal Engine artifacts. Treat deployment builds and mixed output cautiously. Discovery rules are now version 5.
- Support pasted paths and recognize mounted Windows data partitions. Include an unsigned portable ZIP and per-user installer with SHA-256 checksums.
- Retain shared-cache analysis, scan history, storage insights, exports, scheduled measurements, manual release checks and local diagnostics. The [old recovery implementation](docs/archive/recovery-vault.md) remains archived.

## 0.2.0-alpha.1

- Add New scan with Windows volume selection, all-fixed-drive scans, temporary folders, and saved workspaces.
- Report native drive capacity, live scan scope, logical observations, warnings, policy skips, and cancellation.
- Add file-manager and copy-path actions, project rescans, path exclusions, and chart drill-down.
- Migrate saved folders into a workspace and persist versioned scope metadata for comparisons.
- Keep production scanning and review read-only.

## [0.1.0-alpha.1]

First public alpha of the StackRinse desktop workbench and source-built CLI.

### Discovery and review

- Scan selected workspace roots for project-local dependencies, build outputs and caches. Browse projects, inspect detection evidence and rebuild implications, and review exact paths in a read-only dry run.
- Recognize supported layouts across Node.js, Python, Rust, Go, CMake, Godot, .NET, Maven, Gradle, Dart Pub and PHP Composer.
- Protect candidates at filesystem and Git boundaries, when evidence is mixed or incomplete, and when excluded by user preferences.

### Storage insights

- Break down observed logical bytes by artifact category or ecosystem, with reviewable and protected totals.
- Save scans locally and compare complete reports that share scan settings and discovery rules.
- Export the current inventory or a saved scan to JSON or CSV from the desktop.

### Distribution and limits

- Serialize initial SQLite page setup across simultaneous launches. Windows Git index checks run without opening a console. Inventory paths and labels use larger type.

- Windows x64 ZIP with an unsigned desktop executable, embedded frontend, launch instructions, dependency notices, build provenance and SHA-256 verification. WebView2 Evergreen is required.
- Actual cleanup, quarantine, restoration and permanent deletion are unavailable. Measured files do not establish recoverable disk space.

[0.1.0-alpha.1]: https://github.com/KlowzyZ/StackRinse/releases/tag/v0.1.0-alpha.1
