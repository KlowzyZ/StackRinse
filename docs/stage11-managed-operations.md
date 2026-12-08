# Stage 11 managed operations qualification

The Windows qualification build exercises the desktop renderer and the Rust backend together with two application-generated CPython 3.12 checked-hash bytecode files. It uses a separate Tauri identifier and an embedded qualification frontend. The binary is compiled for the GUID of a newly attached hosted NTFS VHD. It receives only operation types, two known item ordinals, and a single-use approval token. Ordinary desktop and CLI builds do not register these commands.

## Enrollment and scans

The manager provisions an initially absent, fixed area when the disposable runner explicitly enables initialization. It owns the project source, regenerates each bytecode file into a separate witness, and records the original native identity, logical length, SHA-256, and allocation at registration. The producer runs isolated `py_compile` with a fixed implementation family, embedded source name, invalidation mode, and optimization setting. The source is compiled as data. Nothing imports it or runs project scripts.

The enrollment binds the volume GUID, the native identities of the area, vault, and lease, and both child registrations. The backend retains the verified area and vault handles and a single-process lease. Missing or mismatched enrollment fails closed. Managed project scans use an identity exclusion before directory enumeration, before reading candidate markers, and during candidate measurement. Explicit roots beneath the registered vault are refused. The managed workbench supplies its own scope. Ordinary CLI and Developer Storage do not read this internal enrollment.

The fixture contract excludes arbitrary project directories, external producers and same-user adversaries with write access to the managed area. Volume GUIDs and NTFS file IDs narrow accidental substitution. A copied enrollment, cloned volume configuration, spoofed directory metadata, arbitrary mappings and object identity reuse are not a generally qualified ownership contract.

## Operation decisions

| Operation | Authority and native boundary | Recovery |
| --- | --- | --- |
| Quarantine | A new managed scan and one review of selected registered files. Each file is reopened and checked before a same-volume, directory-relative native move with replacement refused. | SQLite records intent before dispatch. The manager verifies both slots by native identity and SHA-256. |
| Restore | Separate confirmation over a verified quarantine record. The original parent remains pinned and an occupied destination is refused. | Records the intent and outcome in the existing quarantine journal. Restart can reconcile surviving evidence without replay. |
| Permanently remove | Separate irreversible confirmation. Only a verified already-quarantined file, a sole link and default stream, both verified parent chains, an unoccupied original slot, and no unresolved vault operation. Uses normal handle-based NTFS disposition followed by intentional handle close. | Separately versioned disposition records preserve intent. A restart seeing unresolved removal records an ambiguous outcome and performs no replay. |

The batch limit is two independently verified files. Cancellation prevents further dispatch when observed. Allocation at registration, logical operation bytes, and total volume free space are different observations. The VHD test measures volume free space around each operation and does not attribute unrelated metadata changes to the artifact. Same-volume quarantine leaves the artifact allocation in use.

## Production approval boundary

The Cargo feature `managed-qualification`, alternate Tauri identifier, compile-time disposable volume binding, and hosted guards define the exact present activation boundary. Removing those guards would exceed the fixture contract. Qualification on a hosted VHD does not verify physical hardware restart or power-loss ordering.

Before proposing production quarantine, establish a deliberate producer registration with enforceable ownership, revocation and writer coordination on installed systems, and use one durable enrollment across every project and Developer Storage entry point. A production restore proposal also needs permission, conflict and recovery qualification with those same durable identities. Permanent removal additionally needs an independently reviewed retention policy, an independently reviewed disposition contract and explicit approval of that separate operation. No production release or configuration enables these capabilities today.
