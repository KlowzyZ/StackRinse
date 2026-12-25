# Architecture

The Cargo workspace contains a headless discovery library, a terminal client and the Tauri host. Cargo's default members are the core and CLI so terminal development can run independently of WebKit or WebView2. The desktop renderer is a strict TypeScript and React Vite project.

| Component | Responsibility |
| --- | --- |
| `crates/stackrinse-core` | Project and artifact evidence, traversal policy, classifications, logical size inventory, review plans and cleanup |
| `crates/stackrinse-cli` | Explicit roots, cancellation and terminal or JSON presentation |
| `apps/stackrinse-desktop/src-tauri` | Native folder and save dialogs, settings and history persistence, scan lifetime and renderer IPC |
| `apps/stackrinse-desktop/src` | Storage map, project navigation, candidate inspection, review, history and preferences |
| `apps/stackrinse-desktop/e2e` | Browser interaction checks using temporary inventories |
| `benchmarks` | Reproducible, disposable workspaces for traversal measurements |

## Data flow

A scan receives explicit roots, exclusions and protected project paths. Manifest discovery identifies a project and its ecosystems. Rules associate an ecosystem with candidate directory names, additional local evidence, expected rebuild consequences and qualitative cost. The engine reports absolute paths, classification explanations, file lengths, manifest modification times and warnings.

A project reports its effective protection and any mandatory repository-boundary reason. Each candidate reports whether its logical size is complete. The renderer uses these fields to explain protection and partial measurements.

The CLI formats the report directly. The native desktop host runs traversal outside the UI thread and forwards throttled progress events. The renderer uses the report for the category ring, sorting and detailed inspection. Only the native side touches the filesystem. Selecting a candidate for review does not grant a capability to delete it.

## Cleanup

The desktop locks inventory and preferences while resolving requests against the latest scan. Native-only snapshots retain project and folder IDs and a fingerprint of entry metadata. The core rechecks only the owning project and selected subtree for each item, rereads Git protection and reports skipped and failed attempts separately. Windows calls the Shell's recycle-only operation. Permanent deletion uses a separate Safe-only branch. The renderer refreshes inventory after the batch.

## Review snapshots

The core constructs an owned `Plan` from complete, eligible candidates in one report. Its Rust accessors expose a slice and a logical-byte total. CLI JSON and desktop IPC preserve the snapshot fields. Each nonempty change to the review selection requests a fresh plan from the host, which intersects the requested paths with the scan and current protections. Clearing the selection discards the preview.

Report totals are calculated when requested so a filtered CLI view and its JSON totals refer to the same projects. Discovery keeps the full inventory in memory. The explorer shows 40 projects per page and detail and review views show up to 20 candidates per page.

## Local state

The desktop uses Tauri's per-user application configuration directory for `dev.klowzy.stackrinse`. Its settings JSON contains absolute paths, exclusions, protected project paths and appearance preferences. Updates validate the configuration and replace it via a sibling temporary file under a lock. The live scan and dry-run input stay in memory. CLI JSON is written to stdout and can contain full paths.

### Scan history

The desktop stores `scan-history.sqlite3` in Tauri's per-user local application data directory. Bundled SQLite provides transactions, cross-process coordination and versioned schema upgrades. Summary rows are indexed by completion time and can be read without loading project details. Insertion and pruning commit together. The default retention is 50 scans and the UI offers up to 100. The database prunes oldest entries above 24 MiB of encoded records and caps its main file at 32 MiB. SQLite may create a temporary rollback journal during a write. Large snapshots retain totals and breakdowns when project details exceed their budget.

History stores roots, exclusions, warnings, counts, durations, and aggregate project, ecosystem and category observations. The saved scope key is a digest of the canonical, deduplicated roots, normalized exclusions and protections, and the core `DISCOVERY_RULE_VERSION`. Increment that constant when discovery, attribution, or measurement changes affect comparisons. Sprint 4 records retain their fingerprints and read as version 1. Current scans and exports report their rule version explicitly. Project comparisons match paths. Ecosystem bytes follow each artifact's discovery rule, and conflicting evidence is reported once in its own bucket. Scan warnings and incomplete candidate sizes block comparisons. Cancelled and failed scans are excluded from history.

Unreadable, unrecognized or newer databases are preserved. A persistence failure is reported independently of the live scan. To start a fresh database after corruption, close StackRinse and move its history file and any companion journal out of the app data directory together. Keep the originals if recovery is needed. OS user permissions and a trustworthy app data directory are assumed.

Exports are generated by the native host from a live or saved observation, with JSON and spreadsheet-safe CSV formats. A native Save dialog supplies the destination, and the report is written to a temporary sibling and published only after serialization succeeds. Existing files are preserved. The renderer supplies a report source and format.

## Extending discovery

Add an ecosystem marker and describe the artifact's required evidence in the core rule table. Marker groups can require one marker or a conjunction. Nested markers inspect each ancestor before looking for the leaf. Cache signatures use small reads through no-follow file handles. The scanner retains the observed marker evidence for protected artifacts and checks the original marker again before allowing review. Include a tool-generated fixture and lookalikes with absent evidence, tracked content, links, ambiguous files and nested projects. Keep executable project commands outside discovery.

## Scan Experience 2.0

The React workbench owns temporary selection and passes a tagged scope to Tauri when the user starts the scan. The host resolves workspace IDs from settings, rechecks the Windows volume identity, and runs the shared discovery engine off the renderer. Each scan replaces the in-memory review session.

The settings document adds versioned locations with workspaces, monotonic IDs, path exclusions, and up to eight recent selections. Legacy roots appear in the migrated **Saved folders** workspace. The existing file lock and atomic replacement persist the migration on the next settings write. The Tauri identifier and per-user directories stay compatible.

SQLite schema 2 adds scope metadata to bounded JSON payloads via a transactional version bump. Legacy snapshots retain their prior comparison keys. New fingerprints include normalized roots, mode, workspace or volume identities, rule and traversal versions, exclusions and protection preferences. A workspace rename keeps its identity. A changed drive letter or scope starts a distinct comparison series. Project-only rescans and cancelled scans are excluded from history.

## Developer Storage

The core has an explicit developer storage domain alongside the project scanner. The catalog maps supported environment overrides and platform defaults to bounded tool-owned subpaths. The renderer submits selected catalog identities and paths, which the core resolves again before measuring. Project and developer storage requests share the scan reservation, cancellation and throttled progress channel. Fresh storage reports have a separate session slot for export. The project plan builder only accepts project inventories.

The global walker uses native metadata for filesystem boundaries and repeated hard-link identities. It keeps a bounded traversal stack and an identity set for observed multi-link files. Paths and entry lengths are aggregated into one observation per selected location. Counts and provenance identify partial measurements, policy skips and aliases. The inventory does not expose child paths. See the [accounting method and platform limits](developer-storage.md).

Opt-in history stores global observations in the existing bounded JSON columns. Legacy payloads default to the project domain. The SQLite schema, settings and operation journal retain their existing formats. Complete global snapshots compare only against their own domain, identical versions, normalized exclusions and protections, and the same selected locations and observed root identities. Global exports use a distinct JSON kind and typed CSV rows while existing project export fields keep their meanings.

## Cleanup and review state

Manual dry-run selections are evaluated from the current in-memory scan only. Each response contains an immutable inventory preview and reasons for paths left out. A persisted review policy version advances under the settings lock when roots, protection or exclusions change. Reverting preferences through another app instance does not revive an earlier preview. This is application-level revocation. The filesystem and Git state can still change independently.

`stackrinse_core::cleanup::clean` is shared by the CLI and the desktop `clean` command. It groups the selection by project, scans each project again, and acts only on items whose fresh tier still allows the requested method. It then calls the platform Recycle Bin or Trash (`IFileOperation` on Windows, `NSFileManager` on macOS, the freedesktop Trash on Linux) or, for an explicit permanent request, removes a Safe item. Every attempt is appended to a JSON Lines log. A failed item is reported and never retried another way. [Safety](safety.md#how-cleanup-works)

## Storage Insights

The core reduces a current inventory to bounded rankings, concentration and uncertainty observations. It uses native path ordering to resolve ties and emits at most six items per ranking. The application derives insights during a scan and renders the compact result. Rankings never create cleanup plans.

History applies its existing scope checks before deriving decreases, increases, top-three concentration or shared-store changes. Observed lockfile names and manifest times are additive JSON payload fields. Older snapshots omit them. Derived ranks are never required to deserialize history and are not stored by the desktop.

## Desktop startup and navigation

The renderer loads settings once for preferences and initial automation state. The first History read checks for a database before opening SQLite. History, Automation, Storage Insights and Settings load their renderer modules on navigation. Overview retains a bounded ranking and summary for the current report across route changes. [Native lifecycle](native-lifecycle.md)

## Automation

Profiles bind requested workspace, directory, drive or catalog scopes to observed paths and native identities. The desktop renderer schedules wake-ups only when a run or an optional periodic observation is enabled. Native code owns validation, UTC deadline policy, durable claims and scan cancellation. Invocations share a process-local slot and an OS-held inventory lock across app instances. An interrupted claim stays recorded and its scheduled occurrence stays advanced.

Automation is an additive, versioned section of the settings document. Updates use the existing private settings store and atomic replacement. Compatible history baseline selection and insertion share a SQLite transaction. Profile scope keys include verified root bindings so replacements at a familiar path start a new series. An automation observation may save history and display an alert. Interactive review state remains exclusive to an explicit interactive scan. [Automation guide](automation.md)

## Distribution and diagnostics

The About distribution module keeps release discovery and diagnostics outside startup. Rust owns the fixed HTTPS release endpoint, platform and channel matching, and the short-lived in-memory cache. Diagnostics serialize an allowlisted build payload and reuse the atomic no-overwrite inventory export writer after the native Save dialog. Neither path participates in inventory or cleanup authorization. [Release checks](updates.md) · [Diagnostic report](diagnostics.md)
