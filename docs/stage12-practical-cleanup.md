# Practical cleanup on Windows NTFS

The first contract covers one existing CPython 3.12.10 checked-hash bytecode file per opted-in ordinary project, with optimization level zero and the original absolute source filename. The hosted driver creates the project and runs `compileall` before StackRinse starts. The application sees an existing cache, takes a bounded snapshot from a held adjacent source, and compiles only that snapshot in private scratch. Full byte equality and native identities are required. This never imports the project module. A source change, modified output, timestamp or unchecked-hash format, a mixed cache, or a recognized repository anywhere in the project ancestry refuses enrollment.

The workbench uses the existing recovery engine. A fresh project scan and single-use reviewed selection bind exact known files. It rechecks source, artifact, ancestry, vault and applicable exclusions or protections before dispatch. NTFS moves the open object into a held same-volume vault with no replacement. A separate restore review can return the verified object to its original held parent while the slot is empty. Permanent removal is separately confirmed and uses the existing native disposition and journal. Vault entries use an opaque extension. The reserved vault directory is excluded from project scans and Developer Storage. On Windows, a marker protects the tree after an ordinary same-volume rename.

The threat model covers accidental selection, ordinary concurrent writers, repository markers, protected locations, path and object replacement, application interruption, and restore collisions. External tooling still needs compatible file sharing. Enrollments, vaults and source parents are pinned through affected calls. Ambiguous outcomes are preserved. A hostile process running as the same user can edit application files or deliberately remove an on-disk vault marker. Machine restart and power-loss behavior are outside the hosted process-restart evidence.

Windows Shell recycling was considered. `IFileOperation::DeleteItem` accepts an `IShellItem`, so its Recycle Bin mode would lose the retained-handle identity and no-replace restore boundary that StackRinse already verifies. The same-volume handle-based vault remains the supported operation path.

## Activation decision

The regular executable and installer remain read-only. The hosted executor is gated by the qualification Cargo feature, isolated Tauri capabilities and app identifier, and the build-time VHD GUID. The first installed contract should use an explicit one-project enrollment, a trusted CPython 3.12.10 path and the same reserved same-volume vault below user-writable storage. An installed app must persist the selected scope and validate it before displaying a plan. Opening a normal scan must confer no authorization.

Approve quarantine and restore together for the exact existing-file class only once a standard-user installation proves the enrollment route and recovery persistence. Permanent removal can remain off independently and requires approval of its irreversible confirmation and retention policy. Ordinary timestamp bytecode, tracked projects, Rust targets, JavaScript outputs and shared stores remain read-only discovery. Unsupported files stay in place.

[Stage 11 engine evidence](stage11-managed-operations.md) · [Windows Shell DeleteItem](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-ifileoperation-deleteitem)

## Native evidence and preview decision

The optimized hosted desktop operated on two projects created with CPython 3.12.10 `compileall` before StackRinse enrollment. Quarantine moved both files. After restarting, Windows UI Automation restored `classify.cpython-312.pyc` and separately confirmed removal of `normalize.cpython-312.pyc`. A third app launch displayed the two journal outcomes. An independent read-only verifier checked original producer and restored hashes, verified both source files were unchanged, and confirmed both slots were absent for the removed file.

| Operation | Logical bytes | Allocated bytes | Free space before | Free space after |
| --- | ---: | ---: | ---: | ---: |
| Quarantine or restore classify | 70,236 | 73,728 | 162,906,112 | 162,906,112 |
| Quarantine normalize | 279,134 | 282,624 | 162,906,112 | 162,906,112 |
| Permanent removal of normalize | 279,134 | 282,624 | 162,906,112 | 163,188,736 |

The 282,624-byte increase matched the file's allocation on this disposable VHD run. It measures free space inside NTFS. Host backing-file size and power-loss durability were not measured.

- **Quarantine proposal.** Limit the first installed pilot to one opt-in local fixed-NTFS project and one evidenced bytecode file in its conventional cache. Obtain the root through the native folder picker and bind the plan to an ordinary completed scan and immutable backend enrollment. Resolve an explicitly trusted CPython 3.12.10 executable. Use the same reserved, marked vault on that volume. Hold the regular settings lock through dispatch.
- **Restoration proposal.** Qualify and enable it with quarantine for the same pilot. Require a separate confirmation for one persisted item. Before every restore, revalidate the original parent, vault, current protections and the empty original slot. A conflict keeps the file in the vault and does not change its location.
- **Permanent removal proposal.** Keep this route separate from quarantine and restore. The hosted operation proved separately approved native disposition. The [installed acceptance guide](cleanup-activation-acceptance.md) defines the current retention and confirmation policy and the remaining standard-user permission checks.

The remaining integration check is one standard-user installation using the production shell with the narrow enrollment adapter connected to its scan and review routes. Run the owned-project workflow across restart in that profile and verify that the ordinary release command allowlist still has no execution commands. Once the exact pilot is approved, prepare one private comprehensive preview with that contract and the read-only features. This milestone did not publish or replace a release.

[Optimized native run](https://github.com/KlowzyZ/StackRinse/actions/runs/48575025728) · [Screenshots and records](https://github.com/KlowzyZ/StackRinse/actions/runs/48575025728/artifacts/16420276334)
