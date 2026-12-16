<p align="center">
  <img src="apps/stackrinse-desktop/src-tauri/icons/128x128.png" alt="" width="72" height="72">
</p>

<h1 align="center">StackRinse</h1>

<p align="center"><strong>Clean builds. Keep code.</strong></p>

<p align="center">
  <a href="https://github.com/KlowzyZ/StackRinse/actions/workflows/checks.yml?query=branch%3Amain"><img src="https://github.com/KlowzyZ/StackRinse/actions/workflows/checks.yml/badge.svg?branch=main" alt="StackRinse checks on main"></a>
  <a href="https://github.com/KlowzyZ/StackRinse/releases"><img src="https://img.shields.io/badge/release-public_alpha-157F69" alt="Release: public alpha"></a>
  <a href="https://github.com/KlowzyZ/StackRinse/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-MIT-475569" alt="License: MIT"></a>
</p>

Find out where your development projects use disk space. StackRinse is an open-source desktop app and CLI that measures dependencies, build outputs, and caches, then shows why each folder was flagged and what it may take to rebuild it.

**[Releases](https://github.com/KlowzyZ/StackRinse/releases)** · [Screenshots](docs/screenshots/README.md) · [Safety model](docs/safety.md) · [Contributing](CONTRIBUTING.md)

![StackRinse on Windows showing a storage breakdown for a sample development workspace](docs/screenshots/windows-alpha/dark.png)

*Windows public alpha on NTFS with sample projects.* · [Dry-run preview](docs/screenshots/windows-alpha/dry-run.png) · [Scan comparison](docs/screenshots/windows-alpha/comparison.png)

## Start here

1. Open the [public alpha release page](https://github.com/KlowzyZ/StackRinse/releases/tag/v0.1.0-alpha.1) for Windows x64.
2. Compare the portable archive's SHA-256 with the checksum listed on that page, then extract the archive.
3. On Windows 10 or 11 (x64), make sure [Microsoft Edge WebView2 Evergreen Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) is installed, then open `StackRinse.exe`.

The portable build is unsigned and does not need an installer or a development server. Follow your organization's policy for unsigned applications. For Linux or macOS, use the [source build instructions](#build-from-source).

## What you can do

**Public alpha `v0.1.0-alpha.1`**

- **Find the biggest contributors.** Scan selected project folders and break down observed storage by project, ecosystem, or artifact type.
- **Inspect before acting.** See exact paths, detection evidence, rebuild considerations, and reasons an artifact is protected. Preview a selection with a dry run.
- **Track changes locally.** Compare complete scans with matching scope and rules, or export an inventory to JSON or CSV.

**In development on `main`**

| Feature | What it adds |
| --- | --- |
| [New scan](docs/scan-scope.md) | Select folders from one screen, reuse saved workspaces, or scan selected or all eligible fixed Windows drives. |
| [Developer Storage](docs/developer-storage.md) | Measure selected shared caches, package stores, SDK components, and toolchains separately from project artifacts. |
| [Storage Insights](docs/storage-insights.md) | Rank storage consumers, compare compatible scans, and follow each finding back to its evidence. |
| [Container storage](docs/container-storage.md) | Inspect images, writable layers, BuildKit cache, and volumes on a supported local Docker Engine on Linux. |
| [Automation](docs/automation.md) | Save scan profiles and opt into daily or weekly read-only measurements and local alerts while the desktop app is open. |
| [Cleanup](docs/safety.md#how-cleanup-works) | Move confirmed items to the Recycle Bin or Trash from the desktop review or `stackrinse clean`. Each item is checked on disk again before it moves. |
| [Release checks](docs/updates.md) and [diagnostics](docs/diagnostics.md) | Check for published Windows x64 packages on request and preview or save a local diagnostic report from Settings. |

The current workbench also includes clearer return navigation, a smaller startup bundle and verified native close behavior on Linux. [Desktop lifecycle](docs/native-lifecycle.md) · [Accessibility audit](docs/stage7-audit.md) · [Privacy](docs/privacy.md) · [Distribution support](docs/distribution.md) · [Product readiness](docs/stage9-readiness.md)

These development features are not part of the public Windows alpha above. See the [changelog](CHANGELOG.md) for details.

## Safety and privacy

- **Nothing moves without your confirmation.** The public alpha is read-only. On `main`, cleanup moves only the items you confirm to the Recycle Bin or Trash, and you can restore them from there. Permanent deletion is a separate CLI option for Safe items only.
- **Folder names alone are not enough.** StackRinse checks project and artifact evidence and applies filesystem and Git protections. Incomplete or uncertain findings can be excluded from review.
- **Observed size is not reclaimable space.** A logical byte count measures file lengths seen during a scan; it does not predict how much physical space the filesystem would free.
- **Scans run locally.** Settings and saved history stay on the device. Exports can include local paths, so review them before sharing.

See [ecosystem coverage](docs/ecosystems.md) for supported layouts and [the safety model](docs/safety.md) for traversal and review limits.

## Build from source

### CLI

Install stable Rust and Cargo. Run these commands from a checkout of the repository:

```sh
cargo run --locked -p stackrinse-cli -- scan ./projects
cargo run --locked -p stackrinse-cli -- inspect ./projects --json
cargo run --locked -p stackrinse-cli -- clean ./projects --dry-run
cargo run --locked -p stackrinse-cli -- clean ./projects
```

Replace `./projects` with a folder to inspect. `clean --dry-run` only previews. `clean` shows the plan and asks before moving Safe items to the Recycle Bin or Trash; add `--include-check` to include Check items, `--yes` to skip the question in scripts, or `--permanent` to delete Safe items instead. Each attempt is logged to a local `cleanup-log.jsonl` (`--log` sets the file). Use `--help` to see available options. To install the CLI from the checkout: `cargo install --locked --path crates/stackrinse-cli`.

### Desktop

Install stable Rust, Node.js 22.12 or later with npm, and the [Tauri 2 prerequisites](https://v2.tauri.app/start/prerequisites/) for your operating system.

```sh
cd apps/stackrinse-desktop
npm ci
npm run tauri dev
```

Run `npm run tauri build` to package the desktop app. The standalone browser preview does not provide native filesystem access. See the [architecture overview](docs/architecture.md) for how the desktop and CLI share the Rust scanner.

## Contributing

For core or CLI changes, start with `cargo fmt --all -- --check` and `cargo test --locked`. For desktop changes, also run `npm run build` and `npm run test:e2e` from `apps/stackrinse-desktop` after installing the [test prerequisites](CONTRIBUTING.md). The [benchmark guide](benchmarks/README.md) explains how to measure scan performance on synthetic fixtures.

A useful first contribution is a small test fixture that distinguishes a generated artifact from a same-named folder containing user files. If you report a detection issue, include the StackRinse version, operating system, and the smallest sample that reproduces it. Redact personal paths.

- [Contributor guide and test workflow](CONTRIBUTING.md)
- [Report a bug or suggest an improvement](https://github.com/KlowzyZ/StackRinse/issues)
- [Roadmap](docs/roadmap.md) · [Code of conduct](CODE_OF_CONDUCT.md) · [Security reporting](SECURITY.md)

StackRinse is built by **KLOWZY** and released under the [MIT License](LICENSE).
