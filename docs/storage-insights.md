# Storage Insights

Open Storage Insights from the sidebar or Overview. Project artifacts and shared developer storage each have a separate current measurement and saved comparison. Nothing here observes personal activity or estimates physical storage recovery.

| Observation | Evidence |
| --- | --- |
| Largest projects | Observed candidate file lengths, including a separate count and size for protected or incomplete candidates. |
| Storage concentration | Logical bytes attributed to ecosystems or categories. Shared developer storage buckets use only bytes attributed after deduplicating known hard links. |
| Investigation priorities | Up to six nonzero project artifacts from a complete current scan. Each requires a complete measurement, a recorded artifact marker, and an unprotected project and candidate. Descending logical size ranks the list, with native path order breaking ties. |
| Regeneration | Rule-specific toolchain, resolution, network, and locality guidance. A command example is shown for npm, pnpm or Cargo only when observed project lockfile names agree with the artifact evidence. Users decide whether and how to rebuild. |
| Time evidence | Project details distinguish the recognized manifest's modification time from when the inventory was measured. Project Explorer can sort by latest manifest change. A lockfile name or timestamp does not establish activity, validity, or availability of sources. |
| Compatible change | Earlier and later complete snapshots must share domain, roots and volume identities, mode, traversal and rule versions, exclusions and protection preferences. Trend views show decreases, increases, newly observed or missing project paths, and shared location deltas. |

Investigation priority describes inspection order, not cleanup eligibility or deletion safety. Classification and high or unknown regeneration effort are shown independently from size. Multiple Node.js lockfiles suppress a package-manager command example. Unknown registry access, toolchains, locally modified outputs, Git protection and unpublished deliverables can constrain regeneration.

The workbench hides priorities after a cancellation, an incomplete scan or an applicable preference change. Saved trends use the newest comparable pair in the selected domain and show their dates and scope. They do not infer cleanup from a decrease. A moved project can appear as a new and a missing path. Where saved project detail exceeds the retention budget, aggregate comparisons remain available. Unmeasured artifact timestamps and cross-scope first-observed dates stay outside activity reporting.

The native scanner derives current insights once per measurement. Version 1 rankings are transient. Existing JSON and CSV exports retain observed bytes and breakdowns, and add observed manifest modification time and known lockfile names when present in a recorded project. The CLI exposes a separate versioned `insights` section on demand with `scan --insights --json` or `storage --measure ID --insights --json`. Project and shared totals each have their own denominator.

The scan configuration, settings, history, private recovery journal and dry-run authorization remain independent. Insights makes no network requests and does not execute suggested commands. [Filesystem and recovery safety](safety.md)
