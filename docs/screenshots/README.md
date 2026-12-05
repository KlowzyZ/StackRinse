# Interface screenshots


See the [Sprint 8 visual audit](../visual-audit.md) for the current interface and the before-and-after galleries. The examples below illustrate earlier snapshots and the test harness.
The browser interaction suite builds four temporary projects on disk, runs the StackRinse CLI against them, and passes its JSON report to the React application through a test-only desktop transport. The projects represent synthetic development workloads. Sizes shown in the interface are measured logical bytes. The suite exercises the rendered interface independently of native dialogs and platform webviews.

To capture the current interface, install the Rust and desktop dependencies from the main README, then run these commands from `apps/stackrinse-desktop`.

```sh
npx playwright install chromium
STACKRINSE_SCREENSHOTS="$PWD/../../docs/screenshots" npm run test:e2e
```

Set `CHROMIUM_PATH` to use an existing Chromium executable. The folder suffix and scan times vary by run.

[Linux native overview](overview-linux-native.png) shows the Tauri WebKitGTK window during a scan of three disposable projects. The native smoke test used WebKitWebDriver to run the scan from persisted fixture roots, open a project and preview a selected dependency directory through Rust IPC.

[Repository protection](repository-protection.png) shows a disposable project with a Git worktree boundary and a skipped directory inside its build output. The observed byte count and protection reason come from the shared scanner.

The Linux Actions job also drives the embedded application through WebKitWebDriver under Xvfb. It reads a disposable Cargo project through native IPC, checks the two-byte inventory and selected dry-run result, and uploads the measured overview as a short-lived workflow artifact.

[Dry-run review](dry-run-review.png) shows a selected Python cache from the disposable workspace. Removing an entry from this view edits the selection.

## v0.2.0-alpha.1 scan experience

Cloud Chromium rendered the actual React app for these captures. Folder paths come from disposable CLI fixtures. Drive metadata and drive-progress events are synthetic inputs from the browser test bridge.

| Before, browser at 9bad6e7 | After, browser |
| --- | --- |
| [First launch](scan-experience/before-first-launch.png) | [Select all eligible drives](scan-experience/after-all-drives-dark.png) |
| [Scan roots in Settings](scan-experience/before-settings.png) | [Temporary folder selection](scan-experience/after-folders-light.png) |
| | [Saved workspaces](scan-experience/after-workspaces-light.png) |
| | [Live scan progress](scan-experience/after-progress-dark.png) |

## Developer Storage

The Chromium captures use the React workbench and reports measured by the real CLI over temporary synthetic storage. They use a test transport for desktop IPC.

| Surface | Capture |
| --- | --- |
| Before Stage 4, Chromium | [Project overview](developer-storage/browser-before-overview.png) |
| Stage 4, Chromium | [Developer Storage, dark](developer-storage/browser-dark-developer-storage.png) · [light](developer-storage/browser-light-developer-storage.png) |

The Linux workflow also exercises the packaged React frontend inside the native WebKitGTK application, selecting and measuring a temporary cache through Tauri IPC. The baseline and current Linux overview captures both measure the native Cargo fixture.

| Surface | Capture |
| --- | --- |
| Before Stage 4, Linux WebKitGTK | [Project overview](developer-storage/native-linux-before-overview.png) |
| Stage 4, Linux WebKitGTK | [Project overview](developer-storage/native-linux-after-overview.png) · [Developer Storage](developer-storage/native-linux-developer-storage.png) |

## Storage Insights

| Surface | Capture |
| --- | --- |
| Before Stage 5, Chromium | [Overview](storage-insights/chromium-before-overview.png) |
| Stage 5, Chromium | [Dark](storage-insights/browser-dark-insights.png) · [Light](storage-insights/browser-light-insights.png) · [Artifact evidence](storage-insights/browser-insights-evidence.png) |

Chromium ran the real renderer through the test desktop bridge. The fixture produced real project measurements with the CLI, then measured a changed fixture to exercise comparable trends. The Linux embedded WebKitGTK workflow captures its own real Tauri measurements as a CI artifact.

[Container storage in Chromium](storage-insights/browser-container-storage.png) shows the read-only report from an isolated Cloud daemon with shared images and synthetic containers. The hosted Linux workflow also drives the native container measurement through Tauri IPC and uploads that capture.

## Automation

| Surface | Capture |
| --- | --- |
| Before Stage 6, Chromium | [Project overview](automation/browser-before-overview.png) |
| Stage 6, Chromium | [Dark appearance](automation/browser-dark-automation.png) · [Light appearance](automation/browser-light-automation.png) |
| Stage 6, native Linux WebKitGTK | [Scheduled profile and growth evidence](automation/native-linux-automation.png) |

Browser captures use disposable test profiles through the desktop bridge and artifact sizes from the real CLI fixture. The hosted Linux workflow captured a due native profile and an alert for 112 bytes of growth in the disposable fixture through the embedded WebKitGTK application. [Hosted capture run](https://github.com/KlowzyZ/StackRinse/actions/runs/47519052946)

## Stage 7 product experience

| View | Stage 6 Chromium | Stage 7 Chromium |
| --- | --- | --- |
| First launch | [Dark](stage7/before-dark-01-first-launch.png) · [Light](stage7/before-light-01-first-launch.png) | [Dark](stage7/after-dark-01-first-launch.png) · [Light](stage7/after-light-01-first-launch.png) |
| New Scan | [Dark](stage7/before-dark-02-new-scan.png) · [Light](stage7/before-light-02-new-scan.png) | [Dark](stage7/after-dark-02-new-scan.png) · [Light](stage7/after-light-02-new-scan.png) |
| All fixed drives | [Dark](stage7/before-dark-all-drives.png) | [Dark](stage7/after-dark-all-drives.png) |
| Developer Storage | [Dark](stage7/before-dark-developer-storage.png) | [Dark](stage7/after-dark-developer-storage.png) |
| Storage Insights | [Light](stage7/before-light-insights.png) | [Light](stage7/after-light-insights.png) |
| Automation | [Dark](stage7/before-dark-automation.png) | [Dark](stage7/after-dark-automation.png) |

Hosted Ubuntu captured the [native WebKitGTK Overview](stage7/native-linux-overview.png) from a real disposable scan. Hosted Windows captured [native WebView2 New Scan](stage7/native-windows-new-scan.png) after UI Automation opened it and enumerated all four modes.

Captured with the same scripted viewport and CLI-backed disposable fixture on both revisions. Chromium exercises the real renderer through a test-only native bridge. [Product audit](../stage7-audit.md)

## Release information and local diagnostics

Cloud Chromium rendered the production React interface through the browser test transport. Release information and the diagnostic payload in these examples are deterministic fixtures. The screenshots demonstrate presentation in each theme.

| Surface | Capture |
| --- | --- |
| Updates with a prerelease result | [Chromium, dark](stage8/chromium-updates-dark.png) |
| Local diagnostic preview | [Chromium, light](stage8/chromium-diagnostics-light.png) |
| Installed Debian package, disposable project scan | [Native Linux WebKitGTK](stage8/native-linux-package.png) |
| Installed NSIS package, scan mode controls | [Native Windows WebView2](stage8/native-windows-nsis.png) |

The installed app capture was taken on Ubuntu 24.04 under Xvfb. It shows a real Tauri scan of the qualification fixture from an optimized DEB installation. The Windows capture shows the exact NSIS-installed app during the hosted UI Automation probe.
