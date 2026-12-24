<p align="center">
  <img src="apps/stackrinse-desktop/src-tauri/icons/128x128.png" alt="" width="72" height="72">
</p>

<h1 align="center">StackRinse</h1>

<p align="center"><strong>Clean builds. Keep code.</strong></p>

<p align="center">
  <a href="https://github.com/KlowzyZ/StackRinse/actions/workflows/checks.yml?query=branch%3Amain"><img src="https://github.com/KlowzyZ/StackRinse/actions/workflows/checks.yml/badge.svg?branch=main" alt="StackRinse checks on main"></a>
  <a href="https://github.com/KlowzyZ/StackRinse/releases"><img src="https://img.shields.io/badge/version-0.4.0--beta.1-157F69" alt="0.4.0 beta 1"></a>
  <a href="https://github.com/KlowzyZ/StackRinse/blob/main/LICENSE"><img src="https://img.shields.io/badge/license-MIT-475569" alt="License: MIT"></a>
</p>

StackRinse finds dependencies, build outputs and caches in developer projects. Inspect the evidence, select one folder or a group, then move them to the Windows Recycle Bin or your system Trash. Permanent deletion is a separate choice for Safe items.

[Releases](https://github.com/KlowzyZ/StackRinse/releases) · [Screenshots](docs/screenshots/README.md) · [Safety](docs/safety.md) · [Privacy](docs/privacy.md) · [Changelog](CHANGELOG.md)

![Storage overview for a sample workspace](docs/screenshots/beta/overview.png)

## Install on Windows x64

Use Windows 10 or 11 with [WebView2 Evergreen](https://developer.microsoft.com/microsoft-edge/webview2/). Look for **v0.4.0-beta.1** on the [releases page](https://github.com/KlowzyZ/StackRinse/releases) once published. Earlier builds have different features.

1. Download the portable ZIP or per-user installer and the matching **SHA256SUMS.txt**.
2. Run `Get-FileHash -Algorithm SHA256 .\StackRinse-v0.4.0-beta.1-Windows-x64-Portable.zip` in PowerShell, substituting the installer filename if needed. Compare the full hash before opening the package.
3. Extract the entire ZIP and run **StackRinse.exe**, or run the **Setup** executable and launch StackRinse from the Start menu.

The beta packages are unsigned. Windows may warn about an unknown publisher. Follow your organization's policy. Package-manager installation and automatic updates are unavailable.

## Clean a workspace

1. Choose **New scan**. Add or drop folders, paste a path, choose a saved workspace, or select Windows drives. Scanning leaves project files unchanged.
2. In **Projects**, search by path and filter by ecosystem, risk, minimum artifact size or time since a project manifest changed. A recent edit to source code may leave the manifest date unchanged.
3. Open a project to select individual items, or use **Review all Safe** across matching projects. Check rebuild instructions and remove anything you want to keep.
4. Stop active builds and editors. Confirm **Move to Recycle Bin** or **Move to Trash** once. A Safe-only selection also offers **Delete permanently**, which cannot be undone. Cancel stops further items. An operation already in progress can finish.
5. Review each outcome and the refreshed inventory. **History → Cleanup activity** shows recent attempts. To undo a move, open the Recycle Bin and choose **Restore**, or use **Put Back** or **Restore** in Trash while the item is still available.

![Cleanup review for a Python cache](docs/screenshots/beta/review.png)

| Classification | How to use it |
| --- | --- |
| Safe | Generated content with rebuild evidence. Check for hand edits or missing dependencies before removal. |
| Check | May contain local state, editable dependencies or deliverables. Select individually for recycling only. |
| Kept | Protected, tracked, incomplete or ambiguous. Cleanup refuses these items. |

**Logical bytes measure file lengths.** Recycling normally leaves disk usage unchanged. The drive view measures free space separately and includes other applications' activity. Compression, sparse files and hard links can affect space recovered after deletion.

See [ecosystems](docs/ecosystems.md) and [scan boundaries](docs/scan-scope.md). [Developer Storage](docs/developer-storage.md) measures shared caches separately. [Storage Insights](docs/storage-insights.md), scan comparisons, JSON and CSV exports, [automation](docs/automation.md) and [manual update checks](docs/updates.md) remain available. Scheduled profiles only measure storage.

## CLI

```sh
cargo build --release --locked -p stackrinse-cli
stackrinse scan ./projects --min-size 100MB
stackrinse inspect ./projects --json
stackrinse clean ./projects --dry-run
stackrinse clean ./projects --yes
```

Run the compiled CLI from `target/release` or add it to your path. The last command recycles Safe items. Add `--include-check` only after inspecting those folders. `--permanent --yes` deletes Safe items without another prompt. See `stackrinse clean --help` for exclusions and logging options.

## Build from source

Install stable Rust, Node.js 22 or newer and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/). On Windows use MSVC, the Windows SDK and WebView2. Linux and macOS are source builds.

```sh
cd apps/stackrinse-desktop
npm ci
npm run build
npm run tauri -- dev
```

Run `cargo test --locked --workspace` at the repository root. For UI tests run `npx playwright install chromium` and `npm run test:e2e` from the desktop directory. See [Contributing](CONTRIBUTING.md) and [Windows distribution](docs/distribution.md).

[MIT license](LICENSE) · [Report a security issue](SECURITY.md)
