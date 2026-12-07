# Stage 9 readiness and Stage 10 acceptance

Stage 8 ended at `93ce7dd7c8c848e995d97aec20052ab872180a27`. Stage 9 concentrated on the unresolved recovery boundary first. It preserved the production entry points, the existing public alpha and the unpublished candidate.

## Readiness matrix

| Surface | Status | Evidence and next gate |
| --- | --- | --- |
| Project discovery, folders and workspaces | Qualified for hosted read-only workflows | Desktop and CLI regression fixtures cover project evidence, Git and exclusions, cancellations, overlapping scopes, Unicode paths and project drill-down. The four scan modes are present in Windows UI Automation. |
| Whole-drive discovery and storage accounting | Partially qualified | Hosted Windows volume and isolated mount fixtures cover identity, cross-volume boundaries and hard-link accounting. Real Windows HDD, NVMe, removable, restricted profile and cloud-provider behavior needs hardware and account qualification. |
| Developer Storage, Insights, history and export | Qualified for exercised read-only domains | Existing native and browser tests cover package caches, compatible comparisons, trend navigation, JSON and CSV, cancelled inventories and logical totals. Shared caches, SDKs and toolchains require their own mutation contract. |
| Automation and local alerts | Qualified for foreground operation | Scope consent, restart, scheduling, cancellation, alerts and shared scan locking have fixture coverage. Native tray, actual notifications, login registration and hidden-window timer behavior are deferred. |
| Container storage | Partially qualified | Linux loopback-local Unix socket observation is qualified for the existing endpoint rules and the isolated Engine fixture. Docker Desktop requires real Windows/macOS transports and daemon identity. Persistent trends remain disabled. |
| Recovery Center | Qualified for read-only journal projection | The reader checks a bounded memory snapshot, refuses sidecars, missing links and invalid histories, and exposes historical conflicts and uncertainty. An independent source review found no blocker for this scope. |
| Windows NTFS quarantine and restoration | Experimental only | One application-owned, known-content fixture file moved without replacement through retained destination handles. Production still lacks a durable policy and namespace contract for developer projects. |
| Vault identity and process interruption | Experimental only | Live owned-tree vault membership, VHD boundaries and durable SQLite intent recovery were observed with disposable fixtures. Persistent vault discovery exclusion and device durability remain unqualified. |
| Updates and supply-chain | Partially qualified | Production uses an on-demand public GitHub metadata check. A separate test pipeline verifies Tauri signatures, a signed version/target/channel contract and a bounded loopback transfer. Publisher keys, OS signing, production download and installer recovery are external prerequisites. |
| Distribution | Partially qualified | Hosted Windows portable/NSIS launch and data preservation, Ubuntu 24.04 DEB install and launch, and Apple Silicon bundle/DMG structure have evidence. macOS interactive launch and broader Linux packaging remain unqualified. |
| Permanent deletion, automatic cleaning | Unavailable | Needs a separate data-loss and physical-allocation contract and explicit approval. There is no production executor. |

## Recovery evidence and remaining gates

The Stage 3 Win32 attempt returned error 87 for a directory-relative request. Stage 9 exercised the documented NT file-information call using a synchronous file handle, a retained directory handle, and the fixed synthetic leaf. Denying write sharing on the destination directory returned NTSTATUS `0xc0000043` (Win32 32). Allowing the NTFS destination write open while denying delete sharing enabled the tested move and restore. The implementation supplies no absolute-name or cross-volume fallback. Exact source identity, fixed bytes, destination exclusivity and ordinary relocation refusal apply to the exercised NTFS fixture. Existing writable-view, hard-link, locked writer, case-variant and junction probes remain bounded to their tested contracts. [Microsoft directory-relative structure](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information) · [Stage 9 NTFS PR](https://github.com/KlowzyZ/StackRinse/pull/43)

The synthetic worker keeps a cooperating-writer lease and changes its journal only inside newly created temporary roots. On interruption, a separate test process reopens the journal, verifies its format and observed parent identities, reads both locations, verifies the exact payload and object ID, and commits only a report transition. The tests preserve both files on a restoration conflict and refuse stale or expired decisions. They do not prove SQLite authenticity, defeat a hostile same-user rewriter, establish durable directory entry flush ordering, or qualify machine restart or power loss.

The vault probe recognizes a retained directory's native identity at its renamed location and in nested selections inside the owned tree. It refuses junction aliases and spellings it cannot verify. The production scanner has no persistent vault registry. Volume serial and file ID do not establish persistent uniqueness across volume clones or identifier reuse. A mount exposing only descendants, alternate namespace spellings, and moved ancestors above the retained fixture remain reasons to refuse real operations. No ordinary build output, dependency store, Git working tree or generated directory is eligible. Real-project mutation requires an enforceable writer and policy contract, independent native review and explicit maintainer approval.

Quarantine, restoration and selected sizes are logical observations. Separate NTFS allocation observations cover sparse files in the existing fixture. Same-volume quarantine usually retains the underlying allocation. Free-space deltas can include unrelated traffic, hard links, compression and shared allocation. A future removal contract must validate live identity, exclusivity, authority and retention before execution and keep measured allocation and observed free space separate. The read-only journal never promises reclaimed physical space.

## Stage 10 acceptance

Recommend an **advanced read-only alpha for comprehensive acceptance**. Keep the current distribution draft unchanged during engineering. A beta decision should follow the acceptance results.

| Acceptance group | Required evidence |
| --- | --- |
| Ready for hands-on product evaluation | First launch, all four scan modes, workspaces, project and shared storage navigation, Insights, comparable history, exports, dry-run review, foreground automation, alerts, read-only Recovery Center and update/diagnostic controls. Exercise both themes, keyboard and compact layouts, incomplete and cancelled inventories. |
| Real hardware and platform sessions | Windows HDD and NVMe throughput and cancellation, restricted and cloud-backed folders, disconnected media, display scaling and assistive technology. Validate true desktop sessions for any hidden-window scheduling, system tray or notification delivery before adding them. Use real Docker Desktop daemons for Windows/macOS transport and identity. |
| Independent security approval | Test NTFS writer quiescence, canonical object/ancestor boundaries, persistent vault exclusions, journal trust and ambiguity across restart, faults and rollback. Review a specific artifact class and an explicit change enabling it. |
| Signing and release infrastructure | Maintainer-controlled signing and key rotation, authenticated channel and update manifests, Authenticode, Developer ID and notarization where relevant, and verified install failure and rollback against compatible user data. |
| Must remain unavailable | Real cleanup, quarantine, restoration, permanent deletion, automatic cleaning, real update installation, unsupported background behavior and persistent container trends. |

[Architecture](architecture.md) · [Recovery contract](recoverable-operations.md) · [Safety audit](recovery-audit.md) · [Distribution](distribution.md) · [Update design](updates.md) · [Benchmarks](../benchmarks/README.md)
