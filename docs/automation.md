# Automation

Use **Automation** in the sidebar to save a reviewed scan scope and optionally schedule it. Ordinary scans still start at **New scan**. A workspace groups folders. A profile chooses which workspaces or other locations to measure and owns its schedule and history preference.

## Scan profiles

Profiles accept explicit folders, selected workspaces, selected eligible fixed Windows drives, or recognized Developer Storage locations. Review the exact paths before saving. StackRinse records local directory identity and volume evidence, checks it again before and after each run, and refuses the run when a saved location is no longer verified. A workspace rename keeps its scope. Changed folder membership, reconnected or replaced locations that cannot be verified, and changed environment cache locations require review and resaving. Drive selections bind to volume IDs and mount paths. The profile never absorbs an additional drive.

Use **Run now** to measure on demand, **Edit** to review scope, or **Rename only** to change a name without rebinding. Duplicate copies the chosen scope with scheduling off. Removing a profile removes its local run and alert records and preserves inspected files and saved inventory history. Profile runs use the current global exclusions and protection policy. History saving is optional. Automation does not create an interactive cleanup review.

## Scheduling and background operation

Daily means every 24 hours and weekly means every seven days from the time a schedule is enabled or its configuration changes. These are fixed UTC elapsed intervals. Next and last times display in the device's local timezone. Timezone and daylight-saving changes may shift the displayed hour. A manual run leaves the scheduled occurrence intact.

Schedules require explicit enablement. Recurring selected drive scans also require a separate confirmation. A scheduler tick acquires the same cross-instance inventory lock as manual scans before claiming an occurrence in an atomic settings update. If another scan holds the lock, the window retries at a limited rate. A run can start up to two minutes after its planned time, provided the app had already started. Occurrences missed while closed, asleep beyond that window, or blocked by another scan are recorded once per profile and advanced to the first future occurrence. An interrupted claim gets an Interrupted record the next time an instance can acquire the lock. It cannot be replayed automatically. An enabled schedule on the interrupted profile pauses until the user reviews the scope and resumes it. Forward clock jumps skip expired windows. Backward jumps wait for a future planned time.

The app window drives the scheduler from a single timer. It checks wall time at most once a minute between due occurrences, and it has no scheduling timer while profiles and periodic checks are disabled. When an operation is due or a lock is busy, native calls are spaced by at least 15 seconds per window. Resume, clock and window focus events can affect webview timer delivery. Closing the app stops monitoring. StackRinse installs no service, tray agent, or login item.

## Local alerts

| Observation | Method |
| --- | --- |
| Low available space | Opt-in Windows fixed-drive capacity readings, at most once every five minutes. Available space can trigger below a configurable absolute or percentage floor. Unknown readings stay unknown. |
| Project or shared storage growth | A complete, saved profile measurement compared with the most recent earlier complete profile inventory in the same domain with matching scope, directory and volume bindings, rule versions, exclusions and protection policy. Manually scanned history still has its own comparisons. Replacing a directory at the same path and resaving its scope starts a new baseline. Thresholds apply to observed logical growth across the profile scope. |
| Scheduled failures | Incomplete, failed or unavailable scheduled measurements. Missed and interrupted occurrences appear in recent run records. |
| Recovery records | Optional observation of the existing read-only recovery journal. The alert links to Recovery Center. |

An active condition produces one alert episode. Repeated samples update its evidence. Dismissal applies throughout that episode. A later breach can alert again after the previous condition has resolved and the configured interval since the previous alert has elapsed. Choose 30 minutes, 2 hours, or 24 hours. All alerts are in-app, with no external delivery or lock-screen text. Changes in observed bytes carry no claim about physical recovery.

Settings use atomic replacement and a cross-instance lock. Old settings start with no profiles or schedules. The versioned section holds up to 32 profiles, 96 run events and 96 alerts. Inventory retention still applies to optional profile measurements saved in History. Recovery journal retention is independent.

## CLI automation

Use an explicit folder scope and check complete observations against a logical size ceiling.

```sh
stackrinse check ./projects --above 10GiB --json > report.json
status=$?
```

```powershell
stackrinse check C:\work --above 10GiB --json | Set-Content -Encoding utf8 report.json
$status = $LASTEXITCODE
```

JSON format version 1 reports the observation, limit, result, and warning count. Exit codes are 0 for within limit, 4 for exceeded, 3 for incomplete, and 130 for cancelled. Operational and argument failures use 1 and 2. The limit is strict and equality is within range. Profiles and schedules are managed by the desktop. The CLI shares its existing scanner, flags, and explicit scopes without creating a second preferences store.

## Platform scope

Windows has native drive capacity and eligible drive selection. Linux and macOS use verified folder and developer storage paths. Docker observation remains Linux-only and session-only. Custom discovery rules, monthly calendar scheduling, startup at login, tray behavior, closed-app monitoring, and OS notifications require separate validation. [Container storage](container-storage.md) · [Safety](safety.md)
