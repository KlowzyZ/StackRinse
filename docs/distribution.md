# Distribution qualification

## Distribution audit

The previous Windows workflow already validated the portable archive, the x64 PE header, version metadata, icons, embedded production assets and dependency notices. Stage 8 puts native smoke testing before portable artifact delivery. The qualification workflow exercises platform bundles independently and emits only QA evidence. It has read-only repository permissions and no signing or publication credentials.

The build checks that Cargo, npm, Tauri and Windows version metadata agree and retains the application identifier `dev.klowzy.stackrinse`. Artifacts carry the source commit, target, toolchain versions, license and selected runtime dependency notices. Checks use locked npm and Cargo dependencies, pinned release-specific actions and a hash-verified license listing tool. SHA-256 and content checks identify the tested package. Bit-for-bit reproducibility across runner images has not been established.

## Support matrix

| Platform and format | Qualification path | Distribution |
| --- | --- | --- |
| Windows x64 portable ZIP | Archive and PE verification, embedded frontend and icons, launch from extraction with WebView2 and native scan control checks | Existing unsigned public alpha |
| Windows x64 NSIS | Current-user installer, Start Menu entry, installed-app integrity, native launch, SQLite migration, reinstall and removal fixture | Internal qualification |
| Ubuntu 24.04 x64 DEB | Package contents, runtime linkage, desktop metadata, native WebKitGTK fixture scan, history and review, and removal on a disposable runner | Internal qualification |
| macOS arm64 app and DMG | App metadata, architecture, notice resources, disk-image integrity and read-only mount with matching executable | Internal structural qualification |

The Windows portable distribution requires WebView2 Evergreen. It has no compiler or development-server dependency. Unsigned packages are subject to normal operating-system controls. The NSIS configuration defaults to a per-user install. The hosted token qualification does not establish standard-user installation on clean Windows 10 and 11. Historical runtime migration tests and same-version reinstall are distinct from upgrade from an older installed build.

The Debian test runs on Ubuntu 24.04 with WebKitGTK 4.1 in a disposable runner. Broader distribution compatibility, AppImage and RPM are unqualified. The macOS package evidence covers Apple Silicon structure. Native GUI launch, Developer ID, notarization, Gatekeeper and Intel packages require further qualification.

## Package workflow

The read-only [Internal distribution qualification workflow](https://github.com/KlowzyZ/StackRinse/actions/workflows/distribution-qualification.yml) is available for the default branch and relevant pull requests. Package tests run only against disposable hosted profiles. They do not deliver executables, change GitHub Releases or use release secrets. The existing Windows release smoke and artifact encryption requirements still apply for future authorized portable release builds.

The optimized production resource test uses Linux WebKitGTK under Xvfb. See the [benchmark methodology](../benchmarks/README.md) for the source revisions, fixture and measurement definitions.

[Update checking and signing](updates.md) · [Native lifecycle](native-lifecycle.md) · [Existing Windows portable qualification](releases/windows-qualification.md)

## Stage 8 evidence

The [package workflow](https://github.com/KlowzyZ/StackRinse/actions/runs/47578446774) qualified the portable ZIP, the current-user NSIS installation and its removal, the Ubuntu package, and the Apple Silicon bundle and disk image. Windows UI Automation verified the scan mode controls and normal close for the installed app. It seeded a legacy SQLite database, observed migration from schema 1 to 2 and verified retention. The settings file, migrated history and an unreadable recovery record fixture survived same-version reinstall and silent uninstall. The test verifies the installed executable against the built image with only Tauri's documented package marker changed. It verifies the portable executable against its unbundled source byte for byte.

The [integrated package run](https://github.com/KlowzyZ/StackRinse/actions/runs/47578480543) passed all three platforms again at the measured Stage 8 source revision. The Windows release checker fetched the real official GitHub feed over HTTPS without credentials and found the public alpha. Windows inspected the exact executable after ZIP extraction and after NSIS installation. The build metadata and internal archive checksum are in the Actions evidence.

The [cross-platform integrated checks](https://github.com/KlowzyZ/StackRinse/actions/runs/47578473930) passed workspace formatting, Clippy and tests, CLI tests, frontend production build, 34 Chromium tests, native Windows window control testing and the native Linux smoke. Linux exercised a real file dialog cancellation and confirmed the preview from live Rust IPC. The [screenshots](screenshots/README.md#release-information-and-local-diagnostics) distinguish browser fixtures from installed native applications.

The frontend production npm audit reported zero known advisories in this run. The GitHub advisory query for the locked `ureq`, `rustls`, `ring` and `rustls-webpki` versions returned no matches. These checks covered the tested advisory sources and selected versions. License listings, checksums and build metadata accompany the test artifacts. A full machine-readable SBOM, signed build attestations and OS publisher trust remain future release gates.

## Stage 9 installer checks

The optional hosted `published_alpha` check launches the public portable alpha from a SHA-256-pinned archive and hands its disposable profile to the internal NSIS build. The package check verifies the version-one inventory and retention setting, migration to schema two, and byte-for-byte preservation of the checked application data through reinstall and uninstall. The separate `refused_install` case selects a path whose parent is an existing fixture file. NSIS can substitute its default for an invalid command-line override. For silent installs, StackRinse checks that an explicit destination survives that step before app files and shortcuts are written. Installer runtime setup, filesystem errors during copying, and signed rollback have separate qualification requirements. [Hosted portable-to-NSIS handoff](https://github.com/KlowzyZ/StackRinse/actions/runs/47952099080) · [Initial blocked-destination failure](https://github.com/KlowzyZ/StackRinse/actions/runs/47953365448/job/147096969550)

An alternate standard-user trial received Windows `E_ACCESSDENIED` from known-folder lookup before either executable launched. The hosted profile result does not qualify a clean Windows 10 or 11 standard-user sign-in. [Alternate-user trial](https://github.com/KlowzyZ/StackRinse/actions/runs/47944703704/job/147067282893)
