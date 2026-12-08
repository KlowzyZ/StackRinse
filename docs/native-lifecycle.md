# Native desktop lifecycle

StackRinse opens one workbench window per process. Closing the main window or quitting the application through the operating system ends that process and its foreground monitoring. Minimizing the window keeps the process alive. The embedded webview can delay timer delivery while minimized or asleep, so normal missed-run rules still apply.

The Tauri host marks shutdown before requesting cancellation of a live scan. It refuses new scan leases during shutdown. A blocking filesystem operation may outlast a cancellation request. The worker retains its lease until it returns or the process terminates. Closing the window is not a request to wait indefinitely for storage I/O.

If an instance finds a previous running profile after acquiring the shared inventory lock, it records the prior run as interrupted. An active schedule on that profile is paused until the user reviews the scope and resumes it. The interrupted attempt is never replayed automatically. A native process exit does not prove that pending writes reached physical storage, and a saved inventory cannot authorize cleanup.

## Platform boundaries

- **Linux** uses WebKitGTK. The hosted native test drives a real window under Xvfb and a private D-Bus session. It verifies foreground monitoring, startup, and native X11 close against isolated application profiles. A separate smoke test exercises native scanning, history, and recovery evidence.
- **Windows** uses WebView2. The hosted check requires an interactive desktop and a registered WebView2 runtime. It reuses the existing UI Automation scan-mode probe and checks normal close for the app process and WebView2 children. The Stage 7 Windows run exercised all four scan mode controls and closed the host and isolated WebView2 processes. A skipped probe reports its prerequisite explicitly. [Hosted Windows and Linux checks](https://github.com/KlowzyZ/StackRinse/actions/runs/47532115446)
- **macOS** builds and runs unit and integration tests in hosted CI. The workflow does not qualify native GUI interactions or sleep and resume.

The hosted Linux X11 test does not provide a distribution desktop tray or OS notification server. Windows and macOS do not yet have a qualified interactive path covering tray registration, permission callbacks, notification delivery and explicit exit. Tray mode, OS notifications, and launch at login are unavailable. Foreground timers belong to the webview, whose delivery while hidden is platform-dependent. A tray implementation needs explicit process ownership and verification of the scan schedule while the window is hidden. Startup registration also needs isolated per-user install and removal verification.

[Automation](automation.md) · [Safety](safety.md) · [Benchmarks](../benchmarks/README.md)

Internal package tests exercise fresh profiles independently of development runs. Packaging cannot qualify scheduling with a hidden window, notification receipt or login registration. See the platform evidence and limitations in [distribution qualification](distribution.md).

Stage 9 reproduced the hosted shutdown timeout. The isolated WebView2 browser process and its crash reporter were still running after the app exited. The Windows close handler now closes its webview through Tauri before the parent window is destroyed. The CI check repeats a normal close with three isolated profiles and retains the original deadline. A timeout reports the process roles without logging command lines or profile paths. [Previous timeout evidence](https://github.com/KlowzyZ/StackRinse/actions/runs/47944405662/job/147066133146)
