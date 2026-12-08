# Stage 10 recoverable cleanup contract

The starting point was main commit `6d07208`. Stage 9 moved a file with fabricated payload bytes. Stage 10 exercises the same NTFS primitive against an actual CPython cache in a newly created project. Its mutation target compiles only into the Windows integration test executable. Desktop, CLI, ordinary scanning, historical reports and automation cannot call it.

## Artifact selection

| Artifact | Evidence | Scope |
| --- | --- | --- |
| CPython 3.12 checked-hash bytecode | The fixture calls the stdlib `py_compile` with a fixed source, embedded filename, optimization level and checked-hash mode. A separate output must reproduce every byte. The plan binds the full SHA-256, native file identity, length, source and parent identities. | Single application-created `fixture.cpython-312.pyc` leaf on NTFS. Unmanaged bytecode, timestamp and unchecked-hash modes, other optimization levels, and recursive cache directories are outside the contract. |
| Rust compiler metadata | An isolated `rustc --emit metadata` probe emitted a 2,207-byte `.rmeta` file on Cloud Linux. | Toolchain, Cargo locks and dependency graph affect regeneration. The compiler output does not enforce ownership or writer quiescence for an installed project. |
| JavaScript bundle and framework caches | An isolated esbuild project emitted a 113-byte bundle on Cloud Linux. That proves producer output for the fixture bundle. | The bundle might be a deliverable. Framework caches may mix editable data and generated content. No JavaScript class was qualified for movement. |

The Cloud Linux producer probe also generated and compared two 217-byte CPython 3.12.14 checked-hash files. SHA-256 was `b5ff59233f3d48a69294c14db42cf6c57fa36a96c0b58fee2efaeb5ccb916a71`. Hosted Windows pins CPython 3.12.10 and logs its own observations. The original production discovery rule identifies a reviewable cache from filenames and adjacent modules. It confers no ownership or authorization.

## Operation and storage evidence

The test creates its own source, project manifest, cache and private same-volume vault. It generates two artifacts in isolation without importing or executing project source. It uses explicitly resolved CI tools, fixed arguments, a bounded wait and an isolated working directory. Git negative cases target an explicit fixture-local repository and worktree. The unit of movement is a regular file with one link and only its default NTFS data stream.

A current complete manual fixture inventory can produce a private one-item plan. In-memory approval binds its epoch and a 30-second monotonic lifetime. The executor captures the epoch before discovery and checks it again before returning a plan. Policy and cancellation are rechecked after the journal commits intent and before dispatch. The policy lock remains held across the native call. A cancellation during that call can only stop subsequent dispatch. There is no batch queue, history-based authorization or restart replay.

The operation retains ancestor handles without delete sharing and refuses reparse, recall, cross-volume and unsupported case-sensitive slots. It opens the file with delete access but refuses incompatible writers. The NTFS rename addresses the source by handle and the destination by a retained directory handle and a fixed leaf name. The filesystem refuses replacement. Both slots are checked through native identity and SHA-256 after the call. Contradictory observations are ambiguous. Restoration starts with a separate approval and never overwrites the original path.

The v1 journal uses SQLite FULL synchronous commits. The Windows writer holds a separately verified non-delete-shared journal leaf through the SQLite connection. A fixture registration binds the drive and directory identities to a process-owned capability and records the producer and source evidence. Restart probes can reopen the journal and record surviving observations. They cannot recreate execution authority. Inside that owned tree, aliased paths are refused and the registered identity can recognize a renamed vault or a nested selection. The scanner does not have a production-wide persistent vault exclusion registry. Volume clones, cross-restart object ID reuse, alternate namespace discovery and arbitrary mount aliases remain gates.

The progress evidence distinguishes the active item, committed journal states, elapsed time, completion, refusal, failure, remaining items and logical bytes moved. It comes from native test operations. The fixture also records allocation at registration from the native file handle. The journal v1 stores logical length, and Recovery Center displays that historical record and its provenance. Free-space deltas are a separate observation. Same-volume quarantine generally leaves allocation in use. A future permanent-removal contract must verify authority, identity, link count, stream evidence and retention again before mutating a vault object. Attribution of physical storage recovery needs a separately measured and qualified volume-level method.

## Approval and further qualification

- Installed projects still need a durable, enforceable producer ownership contract. Adjacent source, deterministic regeneration, and a Git status check do not freeze ownership or external writers.
- The fixture lease coordinates its own operations. It does not stop an arbitrary process with the same user identity from changing namespace entries, attaching alternate streams or modifying the journal. Windows sharing and pinned ancestors narrow those risks inside this fixture.
- Persistent registered vault isolation must cover the real scanner, all supported scan roots and namespace aliases, and trust across restart. NTFS process termination with the kernel still running does not establish machine restart, storage flush ordering or power-loss durability.
- Production quarantine and restoration require approval of an exact artifact and ownership contract, independent safety review, and native release qualification. There is no production or developer-facing execution switch, automatic cleaning, purge, or permanent removal. Global caches, Docker volumes and any Linux/macOS execution require separate contracts.

## Suggested Stage 11 work

Establish an app-managed cache ownership and writer contract for one deliberately registered producer. Bind a durable per-volume vault registry into discovery before opening any production quarantine path. Qualify restart and recovery on disposable Windows storage with an independent reviewer. A separate opt-in restore review should cover moved parents, conflicts and damaged records. Permanent removal and its physical-accounting policy should remain a distinct authority.

[Stage 9 readiness](stage9-readiness.md) · [Recovery protocol](recoverable-operations.md) · [PR #51](https://github.com/KlowzyZ/StackRinse/pull/51)
