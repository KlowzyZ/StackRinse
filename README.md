<p align="center">
  <img src="apps/stackrinse-desktop/src-tauri/icons/128x128.png" alt="" width="80" height="80">
</p>

<h1 align="center">StackRinse</h1>

<p align="center"><strong>Clean builds. Keep code.</strong><br>
Find the <code>node_modules</code>, <code>target</code> folders and build caches filling your disk.<br>
See why each one was flagged. Move only what you confirm to the Recycle Bin.</p>

<p align="center">
  <a href="https://github.com/KlowzyZ/StackRinse/actions/workflows/checks.yml?query=branch%3Amain"><img src="https://github.com/KlowzyZ/StackRinse/actions/workflows/checks.yml/badge.svg?branch=main" alt="Checks"></a>
  <a href="https://github.com/KlowzyZ/StackRinse/releases"><img src="https://img.shields.io/github/v/release/KlowzyZ/StackRinse?include_prereleases&label=release&color=157F69" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-475569" alt="MIT license"></a>
  <!-- Add once they exist:
  <a href="https://github.com/KlowzyZ/StackRinse/releases"><img src="https://img.shields.io/github/downloads/KlowzyZ/StackRinse/total?color=157F69" alt="Downloads"></a>
  <a href="https://crates.io/crates/stackrinse-cli"><img src="https://img.shields.io/crates/v/stackrinse-cli" alt="crates.io"></a>
  -->
</p>

<p align="center">
  <a href="https://github.com/KlowzyZ/StackRinse/releases"><b>Download for Windows</b></a> ·
  <a href="#clean-a-workspace">How it works</a> ·
  <a href="#how-it-decides-what-is-safe">Safety</a> ·
  <a href="#how-it-compares">Compare</a> ·
  <a href="#contributing">Contribute</a>
</p>

<!-- Replace with a 10–15 s GIF: scan → review → Move to Recycle Bin. Keep it under 5 MB. -->
![StackRinse storage overview for a sample workspace](docs/screenshots/beta/overview.png)

---

## Why StackRinse

Every developer machine collects gigabytes of dependencies and build output: `node_modules` from a tutorial two years ago, Rust `target` folders, Python virtual environments, Unity `Library` folders, Gradle caches. Deleting them by hand is slow. Deleting them with `rm -rf` is fast until it hits the wrong folder.

StackRinse treats cleanup like a code review:

- **It needs evidence, not a folder name.** A folder only counts when the project's manifest and the tool's own markers are there. A same-named folder with your files inside is left alone.
- **It respects Git.** StackRinse reads the Git index directly and runs no Git process. Tracked content is never cleaned, and an index it cannot read protects the folder.
- **It explains itself.** Every item shows its path, the evidence found, and what rebuilding it involves.
- **It is recoverable by default.** Each item is checked again on disk, then moved to the Recycle Bin or Trash. Permanent deletion is a separate choice for Safe items only, and a failed recycle never falls back to it.
- **It stays local.** No account and no telemetry. Scans, settings and history stay on your machine.
- **It is small.** The Windows portable ZIP is about 6 MB, built with Rust and Tauri.

## Install on Windows x64

Use Windows 10 or 11 with [WebView2 Evergreen](https://developer.microsoft.com/microsoft-edge/webview2/) (already present on most machines).

1. From the [latest release](https://github.com/KlowzyZ/StackRinse/releases), download the **portable ZIP** or the per-user **Setup** installer, plus **SHA256SUMS.txt**.
2. Check the hash in PowerShell before opening it, for example `Get-FileHash -Algorithm SHA256 .\StackRinse-v0.4.0-beta.1-Windows-x64-Portable.zip`.
3. Extract the whole ZIP and run **StackRinse.exe**, or run **Setup** and open StackRinse from the Start menu.

The beta packages are unsigned, so Windows may warn about an unknown publisher. Follow your organization's policy. Package-manager installation and automatic updates are not available yet. Linux and macOS are source builds.

## Clean a workspace

1. **Scan.** Choose **New scan** and add folders, paste a path, pick a saved workspace, or select Windows drives. Scanning never changes project files.
2. **Find.** In **Projects**, search by path and filter by ecosystem, risk, minimum size, or time since the project manifest changed.
3. **Review.** Open a project to pick single items, or use **Review all Safe** across matching projects. Read the rebuild notes and remove anything you want to keep.
4. **Clean.** Close builds and editors that write to those folders, then confirm **Move to Recycle Bin** once. A Safe-only selection also offers **Delete permanently**, which cannot be undone.
5. **Check.** See the result for each item and the refreshed inventory. **History → Cleanup activity** lists recent attempts. To undo a move, restore it from the Recycle Bin or Trash.

![Cleanup review: one Safe Python bytecode cache with its evidence and rebuild note](docs/screenshots/beta/review.png)

## Recognized ecosystems

| Ecosystem | What StackRinse finds |
| --- | --- |
| JavaScript | `node_modules` from npm, pnpm, Yarn and Bun; Next.js, Nuxt, Vite and Turbo output and caches |
| Python | `__pycache__`, `.pytest_cache`, Ruff and mypy caches, virtual environments |
| Rust | `target` |
| .NET | `obj`, `bin` |
| Java, Kotlin, Android | Maven `target`, Gradle `build`, local `.gradle` caches |
| Flutter and Dart | `.dart_tool`, Flutter `build` |
| Unity | `Library` |
| Unreal Engine | `Intermediate`, `DerivedDataCache` |
| Godot | `.godot` |
| Other | Go and Composer `vendor`, SwiftPM `.build`, CMake and Meson build trees |

Generic folders such as `dist` stay outside the rules, and Unreal's `Saved`, `Content` and `Binaries` are never touched. [Ecosystem coverage](docs/ecosystems.md) explains each rule. Want your stack added? Open a [rule request](https://github.com/KlowzyZ/StackRinse/issues/new?template=rule.md).

## How it decides what is safe

Every item gets one of three tiers before you see it.

| Tier | Meaning | Cleanup |
| --- | --- | --- |
| **Safe** | Generated content with evidence it can be rebuilt, such as `node_modules` with an install marker, a Rust debug `target`, or `__pycache__` next to its sources | Recycle Bin by default; permanent delete allowed |
| **Check** | May hold local state, editable dependencies or deliverables, such as virtual environments, `vendor` trees, Unity `Library` or release builds | Pick one by one; Recycle Bin only |
| **Kept** | Protected, Git-tracked, incomplete or ambiguous | Never cleaned |

Before anything moves, StackRinse scans the item's project again and requires the same tier. It refuses an item that has become a link, a file or a mount point since the scan, and it never follows a link inside an item. On Windows it recycles only on local fixed drives and refuses others rather than deleting. Read the full [safety model](docs/safety.md).

> Sizes are file lengths seen during the scan. Moving items to the Recycle Bin frees no space until you empty it, and compression, sparse files and hard links can change how much space comes back.

## CLI

The desktop app and the CLI share one Rust core.

```sh
cargo install --locked --git https://github.com/KlowzyZ/StackRinse stackrinse-cli
```

```sh
stackrinse scan ./projects --min-size 100MB   # what is taking space
stackrinse inspect ./projects --json          # paths, evidence, rebuild notes
stackrinse clean ./projects --dry-run         # preview, change nothing
stackrinse clean ./projects                   # confirm, then recycle Safe items
```

Add `--include-check` only after inspecting those folders. `--exclude` and `--protect` keep paths out, `--yes` skips the prompt in scripts, and `--permanent` deletes Safe items instead of recycling them. See `stackrinse clean --help` for logging options and exit codes.

## How it compares

There are good tools in this space. Pick the one that fits how you work.

| | **StackRinse** | [npkill](https://github.com/voidcosmos/npkill) | [kondo](https://github.com/tbillington/kondo) | [ClearDisk](https://github.com/bysiber/cleardisk) |
| --- | --- | --- | --- | --- |
| Interface | Desktop app + CLI | Terminal UI (`npx`) | CLI + separate GUI | macOS menu bar app |
| Platforms | Windows packages; macOS and Linux from source | Anywhere Node.js runs | Windows, macOS, Linux | macOS 14+ |
| Detection | Manifest + tool markers, three tiers | Folder names and profiles, flags sensitive apps | Project type detection, 20+ types | Known cache paths, 23 project types |
| Git protection | Reads the Git index; tracked files kept | Not mentioned | Not mentioned | Not mentioned |
| Where files go | Recycle Bin / Trash; permanent only on request | Not stated in README | "Essentially `rm -rf` with a prompt" | Trash |
| Check before moving | Re-scans each item on disk | Dry-run option | Confirmation prompt | Not stated |

<sub>From each project's README, December 2026. Corrections welcome.</sub>

## Build from source

Install stable Rust, Node.js 22 or newer and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). On Windows, use MSVC, the Windows SDK and WebView2.

```sh
git clone https://github.com/KlowzyZ/StackRinse && cd StackRinse
cargo build --release --locked -p stackrinse-cli    # CLI in target/release

cd apps/stackrinse-desktop
npm ci
npm run build
npm run tauri -- dev                                 # desktop app
```

See [architecture](docs/architecture.md) and [Windows distribution](docs/distribution.md).

## Roadmap

- [x] Folder and drive scans, evidence and filters
- [x] Reviewed cleanup to the Recycle Bin or Trash, with on-disk re-checks
- [x] Local history, comparisons, JSON and CSV export, scheduled measurements
- [ ] Larger repositories, slower drives and cloud placeholders tested at scale
- [ ] More mobile and game-editor coverage, checked against real tool output
- [ ] Signed Windows builds, then macOS and Linux packages
- [ ] winget and crates.io packages

Full plan in [docs/roadmap.md](docs/roadmap.md).

## Contributing

StackRinse grows one well-tested rule at a time, which makes it a friendly first project.

- **New here?** Look for [`good first issue`](https://github.com/KlowzyZ/StackRinse/labels/good%20first%20issue).
- **Want your stack supported?** Open a [rule request](https://github.com/KlowzyZ/StackRinse/issues/new?template=rule.md) with the manifest, the tool's markers, and what a same-named user folder might look like.
- **Found a wrong match?** That is the most valuable report we can get. Include the version, OS and the smallest folder layout that shows it, with personal paths removed.

Before a pull request:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

For desktop changes, also run `npm run build`, then `npx playwright install chromium` and `npm run test:e2e` in `apps/stackrinse-desktop`. See the [contributor guide](CONTRIBUTING.md), [code of conduct](CODE_OF_CONDUCT.md) and [security policy](SECURITY.md).

## FAQ

**Will it delete my code?** It is built not to. Rules need tool evidence, Git-tracked files are kept, every item is re-checked before it moves, and the default destination is the Recycle Bin.

**Why are the sizes called "logical"?** They count file lengths. Compression, hard links and the bin itself mean the space you get back can differ.

**Does it send data anywhere?** No. The only request to the internet is the optional release check, which reads the public GitHub release feed when you ask.

---

<p align="center">If StackRinse gave you back some disk space, a ⭐ helps other developers find it.</p>
<p align="center">Built by <a href="https://klowzy.com">KLOWZY</a> · <a href="LICENSE">MIT License</a> · <a href="CHANGELOG.md">Changelog</a> · <a href="docs/privacy.md">Privacy</a></p>
