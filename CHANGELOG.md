# Changelog

## Unreleased

- Move confirmed items to the Recycle Bin or Trash from the desktop review and with `stackrinse clean`. Each project is re-scanned before anything moves, and every attempt is logged. `--permanent` deletes Safe items only.
- Show each artifact as Safe, Check or Kept. Vendored dependencies, virtual environments and other items that can hold local edits are Check.
- Measure links inside artifacts instead of protecting the whole artifact. A link that points outside its project makes the item Check.
- Read the Git index directly instead of running `git`.
- Recognise Yarn 1 `node_modules` and stop treating folders inside dependencies as projects.
- Retire the custom recovery vault and its qualification harness. The code is kept on the `archive/recovery-vault` branch. [Archive notes](docs/archive/recovery-vault.md)

- Prepare a private Windows x64 preview with a matching portable ZIP and per-user installer, checksum verification, and native package checks.
- Measure verified Bun package caches in Developer Storage, including scoped packages.
- Clear all entries in a read-only Cleanup Review in one action.
- Simplify Windows cleanup qualification to one confirmation per operation, with Cancel focused and an itemized warning for single or bulk permanent removal. Vault files remain held until explicitly restored or removed, with no minimum wait or automatic purge. Ordinary production builds remain read-only.
- Add a private Windows preview that uses disposable CPython examples in its own user profile for opt-in acceptance of quarantine, restoration, and permanent removal.

- Read recovery journals through an isolated, bounded SQLite snapshot and explain historical restore conflicts without implying live location validation.
- Qualify directory-relative, collision-safe NTFS movement and interrupted recovery in disposable single-file fixtures. Production remains read-only.
- Verify Tauri-signed update metadata and payloads in a separate test pipeline with disposable keys.

- Add on-demand official Windows x64 release checks with stable and opt-in prerelease channels, bounded plain-text notes, and manual release-page navigation.
- Add a local, previewable diagnostics report with a native Save dialog and a fixed payload that omits paths, preferences and credentials.
- Add internal packaging qualification for Windows x64 portable and per-user NSIS, Debian x64 and macOS arm64 bundles. Measure comparable optimized Linux builds with proportional and private memory accounting.

- Focus first launch on scanning and restore the originating view, scroll and keyboard focus after scan setup or project details.
- Defer secondary view code, avoid empty history database creation, and reuse one validated settings read at startup.
- Request cancellation on native shutdown and pause interrupted profile schedules for explicit review.

- Add scope-bound scan profiles and opt-in daily or weekly read-only schedules for the open desktop app.
- Add in-app storage alerts with compatible history checks, acknowledgement, and cooldowns.
- Add the versioned CLI size check and cross-instance serialization for inventory scans.

- Add explicit Linux Docker Engine storage measurement with separate image, container writable layer, BuildKit cache, and persistent-volume observations.
- Add Storage Insights with evidence-based investigation priorities, project and shared-storage concentration, and increases and decreases across compatible saved scans.
- Record known lockfile names and expose manifest modification and scan observation dates separately. Provide illustrative regeneration commands when evidence supports them.

- Add an explicit Developer Storage catalog and measurement workflow for shared developer caches, dependency stores, toolchains and SDK components.
- Count repeated hard links once within a selected measurement and report project and developer storage totals independently.
- Add Developer Storage snapshots, compatible comparisons and separate JSON and CSV inventory records.
- Recognize generated Meson/Ninja and conventional SwiftPM builds using producer evidence. Protect Godot editor caches that contain export signing state.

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
