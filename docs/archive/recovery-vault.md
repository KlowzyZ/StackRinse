# Retired: custom recovery vault

StackRinse 0.3 explored a custom recovery system: a same-volume vault
(`.stackrinse-quarantine`), a SQLite operation journal, a registry-held vault
identity on Windows, and a qualification harness that ran it only on disposable
NTFS volumes in CI.

From 0.4, cleanup uses the operating system's own Recycle Bin or Trash, with
permanent deletion only when the user asks for it. The vault was retired
because it duplicated what every desktop already offers, while adding about
11,000 lines of code and tests.

## Where the code lives

Nothing was lost. The last commit with the vault is preserved as:

- branch `archive/recovery-vault`
- tag `v0.3.0-alpha.1-recovery` on the same commit, `7a1cbee`

Build the archived Windows preview from that tag with the
`managed-preview` feature, as described in its own README.

## Folders left by the preview

The preview only ever placed items in folders named `.stackrinse-quarantine`,
holding entries named `artifact.stackrinse-held`. StackRinse 0.4 and later:

- never scans, measures or cleans anything inside a folder with either name;
- also excludes renamed directories matching the registered Windows volume and file ID,
- leaves the registry value
  `HKCU\Software\KLOWZY\StackRinse\RecoveryVaultV1` untouched, so the archived
  build still recognises its vault.

To restore an item by hand, move the held folder back next to its project and
give it its original name. To discard it, delete the
`.stackrinse-quarantine` folder yourself once you no longer need it.

## Design records

The vault's design and qualification documents are kept beside this file:
[Stage 10 contract](stage10-cleanup-contract.md),
[Stage 11 managed operations](stage11-managed-operations.md),
[Stage 12 practical cleanup](stage12-practical-cleanup.md),
[Stage 13 installed cleanup](stage13-installed-cleanup.md),
[recoverable operations](recoverable-operations.md),
[recovery audit](recovery-audit.md) and
[cleanup activation acceptance](cleanup-activation-acceptance.md).
