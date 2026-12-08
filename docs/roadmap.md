# Roadmap

## Discovery and review

The shared scanner, CLI and desktop workbench support read-only discovery and dry-run review. The desktop adds local scan history, compatible storage comparisons, and JSON and CSV reporting. CI compiles the native application and runs workspace tests on Linux, macOS and Windows.

The Windows x64 portable alpha has been exercised on Windows 11 with WebView2 Evergreen. Beta qualification should broaden coverage to Windows 10, a clean end-user installation, assistive technology and additional storage configurations. The [Windows qualification record](releases/windows-qualification.md) describes the tested scope.

### Further ecosystem coverage

Android modules can use the Gradle build and project-local cache rules. Flutter packages can use Pub metadata discovery. Android-specific and Flutter-specific intermediates need their own native tool fixtures. Project-local SwiftPM and Meson have conventional build rules. Custom build paths, Unity and Unreal editor data, Xcode and Bundler require producer fixtures that distinguish generated state from sources and deliverables. The [ecosystem audit](ecosystems.md) records the evidence gaps.

### Platform tooling and container inventory

Extend explainable insights with longer compatible series and producer-qualified evidence for other development environments. Extend native volume discovery on macOS and Linux so users can relate project and global logical observations to capacity. Qualify further game and mobile rules against tool-generated output with sources, mixed state and delivery artifacts present. [Deferred cache and container contracts](developer-storage.md)

## Safe cleaning

Start with one platform and a narrowly defined artifact class. Prove candidate identity and authorization across the entire operation. Add switched-ancestor, link, tracked and untracked content, concurrent rename, locked-file, crash and partial-operation fixtures before exposing an executor.

Design recoverable cleanup with its own operation log and verified recovery instructions. Review permanent removal separately. Keep each unsupported mode unavailable on each platform until its safety tests pass.

## Release candidate

The [Stage 9 readiness record](stage9-readiness.md) defines the advanced read-only alpha acceptance scope and the separate signing, native platform and recovery gates.

Stage 10 prioritizes executing a genuinely generated file in the isolated NTFS qualification environment. Stage 11 must extend the producer ownership and persistent vault contract before connecting a production executor. [Stage 10 contract](stage10-cleanup-contract.md)

Measure traversal performance and memory on documented fixtures. Exercise packaged applications on Windows, macOS and Linux, including keyboard navigation, high-DPI and slow or inaccessible volumes. Validate dependency licenses, packaging, installation and upgrade behavior. Stage 8 adds internal package qualification and unsigned, read-only release discovery. Stage 9 should finish standard-user Windows upgrade and uninstall testing, authentic updater and OS signing qualification, and an independent review of narrowly scoped recovery before broader product qualification. Stable publication requires a maintainer decision. [Distribution](distribution.md) · [Update prerequisites](updates.md)

## After Scan Experience 2.0

Qualify the portable build on Windows HDD and NVMe workloads, standard-user NTFS restrictions, disconnected removable storage, folder-mounted volumes, and provider-specific cloud placeholders. Use those results to refine preview accuracy and performance. Continue independent cleanup safety work and evaluate platform-native volume discovery for Linux and macOS.

### Automation qualification

Qualify opt-in tray lifecycle and actual notification delivery with an interactive desktop on each supported OS. Include permission denial, explicit exit, shell restart and standard-user registration and removal before considering launch at login. Expand portable capacity observation only with stable volume identity. Docker Desktop and persistent container trends require isolated desktop daemons and proof that identity distinguishes restart, replacement, and cloned data roots. [Automation](automation.md) · [Container storage](container-storage.md)
