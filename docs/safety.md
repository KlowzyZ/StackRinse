# Reading a scan safely

A scan starts at the roots you select. A match describes why a directory looks like a development artifact. Even a genuine dependency tree or compiler output can contain hand edits, generated source that cannot be reproduced locally, local databases, or the only copy of a build.

## Reading the numbers

Logical size counts file lengths. Sparse files, compression, hard links, snapshots and filesystem allocation can make that figure differ from physical usage. Summing candidate lengths is an inventory estimate. Free space requires a separate, reliable measurement. Moving an item to an operating-system Trash can leave disk usage unchanged.

A timestamp is evidence of filesystem activity. It cannot establish whether a developer still needs the project. Rebuild costs are qualitative. Low means local regeneration is usually straightforward, medium indicates setup or compilation, and high can involve substantial dependency installation or compilation. Unknown means evidence is insufficient to estimate the work. Environment availability, toolchain versions and network access affect all four.

## Protection boundary

The initial implementation offers inspection and dry-run review. It has no filesystem cleanup executor. This write boundary protects tracked files, untracked work and data that changes after discovery even if a detection rule is wrong. Scan selection, an ignored path or a recognized name never grants permission to remove a directory.

Paths and metadata can change between filesystem calls. A read-only report is a snapshot with possible gaps. Reusing a scan-time absolute path for recursive deletion would introduce a time-of-check/time-of-use race.

Protection has two sources. Users can protect a project and its descendants through preferences. Repository boundaries and candidate-level checks apply independently. Removing a preference requires a new scan before reviewing those candidates. A linked worktree, tracked artifact, or inaccessible candidate remains protected when its check still applies.

An incomplete candidate contributes observed bytes to inventory and is excluded from the plan. Expected skips at policy boundaries can produce partial sizes without an operating-system error. An enumeration or metadata error inside a candidate also produces a scan warning. Cancellation makes the whole report ineligible for planning.

Saved scans can be browsed, compared and exported. Dry-run review uses the native application's in-memory scan session and current protection rules. Clearing history removes local database records. Workspace files and previously exported reports are unaffected. Saved and exported reports can contain local root and project paths or paths in warnings. Keep exports private when those paths are sensitive.

Git index verification has a 15-second per-process deadline. A failed or timed-out check protects the candidate. Cancellation also stops an outstanding Git check. A stalled filesystem call can still delay completion.

## Requirements for enabling writes

An executor needs a reviewed, immutable selection bound to object identities, a fresh check of each ancestor and candidate, repository ownership and tracked-content checks, and an operation-time boundary that survives replacement and rename. Each supported platform needs dedicated adversarial temporary fixtures. Refuse the operation where the platform cannot enforce the boundary.

Record intent before a mutation, then record each item's outcome. A failure or interruption can leave a partial result. Report planned logical bytes, data moved to Trash and confirmed space recovery separately. Advertise recovery only when restoration has been exercised on the relevant platform. Permanent deletion requires independent consent.


A future recoverable operation needs a distinct authorization model. On Windows, bind every selected object to its volume and file identity and recheck reparse points, ancestor identities and Git protection through operation-time handles. Treat a changed identity, incomplete inspection, newly applied protection or unavailable recovery mechanism as a refusal for that item. Exercise those outcomes on disposable volumes before introducing any operation API. Today's serialized preview contains paths and observations only.

The [recoverable operation experiment](recoverable-operations.md) specifies the disposable-fixture boundary and open qualification questions.

## Whole-drive scope

The host rechecks volume GUID and filesystem serial, then uses the GUID path. Known service partitions, protected system directories, links, mounted volumes and cloud recall attributes are excluded before descending. Windows drive-directory handles check the resolved path and keep the current directory open during inspection. StackRinse does not request elevation or change ACLs. Access errors restrict completeness. Intentional discovery skips are counted separately from incomplete candidate measurements.

A scan observes a changing filesystem. Windows marker opens use no-recall and no-follow flags. Cleanup, quarantine, restoration and permanent deletion remain unavailable. [Full scan scope](scan-scope.md)

## Recovery records and disk measurements

Recovery Center reads the local operation journal. Its paths describe recorded observations and confer no authority to open, move, restore or remove them. The v1 journal records logical file lengths. The Windows sparse-file fixture measures allocated bytes separately through a native handle. Windows drive capacity can report a free-space difference between observations of the same volume identity. That difference includes unrelated activity. Sparse allocation, compression, hard links and shared blocks complicate attribution. Same-volume quarantine generally leaves its allocation in use.

The Windows fixture writer can be terminated at a durable intent boundary. The parent interprets the surviving journal and both slots without retrying. Process termination leaves kernel caches active. Restart durability, power loss, volume disconnection and storage flush ordering require further qualification. Permanent deletion and purging remain outside executable behavior.

## Shared developer storage

The catalog uses known configuration variables and bounded checks of tool-owned paths. Measurement walks only selected roots and records file lengths, counts and top-level locations. Authentication configuration, package contents and unmanaged runtime data stay outside evidence collection. Known sensitive entries, links and protected locations are skipped. Root changes, inaccessible entries or unsupported identity checks can yield partial reports.

Logical paths can share the same allocation within and across scopes. Developer Storage reports repeated hard links separately, leaves project observations separate, and provides no review candidates. Future shared-store operations require their own ownership, liveness and dependency contracts. Container-managed data requires a separately reviewed daemon interface. [Detailed storage policy](developer-storage.md)

## Investigation priorities

The Insights model reads the current observation data and emits an explanation. It suppresses investigation rankings on partial, cancelled, or stale scans. Protected data may still appear in observed storage totals. Known lockfile names are gathered with metadata only and never consumed for package configuration. Suggested commands remain explanatory text. [Storage Insights](storage-insights.md)

## Automation

Scheduled profiles require explicit configuration. Fixed-drive schedules require an additional confirmation and use only the verified selection. The host verifies saved identity before reading, rechecks scope and policy before writing history, and rejects an ambiguous or changed location. Automatic profiles share the native cancellation and inventory lock with manual scans. History and alert evidence cannot become interactive review authorization. Automation only writes private app state and read-only observations. Shutdown refuses new scan leases and requests cancellation of an accepted scan. An interrupted profile schedule pauses until the user reviews it. [Scheduling and alert policy](automation.md) · [Native lifecycle](native-lifecycle.md)

## Distribution and diagnostics

The About view can check the fixed official public GitHub release feed on request. Selection is platform- and channel-specific. Update installation is unavailable. The local diagnostic report contains build capabilities and supported schemas, with no scan, settings or recovery inputs. [Update architecture](updates.md) · [Diagnostic payload](diagnostics.md)

Stage 9 compared the registry versions in the Cargo lockfile with the [RustSec database snapshot](https://github.com/RustSec/advisory-db/tree/b5747e8b3a855e37e7667a550df07110e553de13). The update raises `serde_json` to 1.0.157 for recent parser advisories and the transitive `cookie` dependency to 0.18.3. The desktop enabled the default cookie features, with the affected encrypted-cookie API disabled. The Linux GTK stack still pins the GLib series carrying a string-iterator soundness advisory. StackRinse does not call that API directly. Follow the GTK/WebKit bindings upgrade and maintenance advisories for transitive `chrono` and `proc-macro-error`. [JSON parser advisory](https://rustsec.org/advisories/RUSTSEC-2026-0650.html) · [Cookie advisory](https://rustsec.org/advisories/RUSTSEC-2026-0594.html) · [GLib advisory](https://rustsec.org/advisories/RUSTSEC-2024-0429.html)
