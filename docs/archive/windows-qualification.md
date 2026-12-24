# Windows x64 alpha qualification

StackRinse qualifies for a public read-only alpha on the exercised Windows configuration. The portable application scanned synthetic projects locally, preserved their files and retained inventory across launches. Beta qualification remains open for a clean end-user installation, broader Windows versions, storage configurations and assistive technology.

## Native application

Windows 11 x64 build 26300.10075, local NTFS and WebView2 Evergreen 158.0.4370.45 were used. The release uses the Windows GUI subsystem, bundled SQLite and embedded HTML, JavaScript, CSS, fonts and icon assets. The app identifier is `dev.klowzy.stackrinse`. Release provenance and the executable checksum ship in `BUILD.txt`.

- Scanned eleven synthetic projects representing all eleven documented ecosystems. The first inventory contained twelve candidates and 27,237,617 logical bytes. Native JSON and CSV exports agreed on the total and used Unicode destination names.
- Selected a folder with the native Windows picker. Inspected project evidence and previewed a 12 MiB candidate. Verified all 34 original fixture files by identity, size, modification time and SHA-256 before introducing a deliberate change.
- Added a 1 MiB file to a synthetic Rust build directory. The saved comparison attributed exactly +1 MiB to that project. After restarting, saved history remained available and the current review was empty.
- Exercised protection, exclusions, retained scan count, both appearances, keyboard focus return, a 640 × 480 content viewport, cancellation during scanning, a missing-root error and native Save cancellation. The app restored preferences after restart. The WebView was exercised at device scale factors 1.0 and 1.25.
- Checked an AMD64 GUI executable, six embedded icon images, the production frontend assets and the extracted archive's launch. The unsigned portable uses Windows system libraries and WebView2 Evergreen.

## Scanner and safety

NTFS tests covered overlapping roots, nested projects, case variants, Git-tracked content, linked worktrees, junctions, symbolic links, restricted directories, incomplete inventories, cancellation and a root disappearing during discovery. A 308-character Unicode path held a sparse file over 5 GiB. The scanner measured its logical length and preserved its identity. A restricted candidate returned a partial inventory and zero dry-run selection.

The production CLI, native command registration and renderer expose inventory, local preferences, history, exports and dry-run review. Export publication preserves existing files. Saved observations supply no dry-run authorization. Experimental recovery code lives in integration tests. The alpha has no operation for mutating inspected projects.

## Regression and performance results

All 58 Windows Rust tests and all 17 Playwright cases passed, including the two optional screenshot cases. Formatting, workspace Clippy with warnings denied, TypeScript checks and the production frontend build passed. A first-open SQLite contention failure was fixed and the four-writer regression passed twenty consecutive additional runs. Windows Git checks now suppress console windows and project paths use larger type.

The release-profile CLI measured 12,301,440 logical bytes across 240 synthetic Node.js projects with 50 generated 1 KiB files each. Five warm full-process scans on the qualification host took 0.593–1.015 seconds, with a median of 0.743 seconds. Other verification tasks were running on the host. These measurements describe this fixture and machine.

UNC shares, removable media, mounted volumes, cloud placeholders, case-sensitive NTFS directories, physical multi-monitor DPI transitions, screen-reader narration and a fresh Windows 10 machine were outside the local qualification. The portable ZIP is the distribution tested for this release.
