# Developer storage

Open Developer Storage from the workbench to list recognized locations. The catalog checks supported paths and marker types. Select rows and choose Measure selected to walk only those trees. The four project scan modes remain available through New scan. On the CLI, storage lists the catalog and storage --measure ID explicitly measures a listed location.

## Locations and provenance

| Tool | Configured location | Portion inventoried |
| --- | --- | --- |
| Bun | BUN_INSTALL_CACHE_DIR or ~/.bun/install/cache | Recognized extracted packages with regular manifests, including scoped packages. Registry metadata and alias directories stay outside the measurement. |
| npm | npm_config_cache or NPM_CONFIG_CACHE, otherwise the npm platform default | Content objects under _cacache/content-v2 with its sha512 directory. |
| pnpm | npm_config_store_dir, NPM_CONFIG_STORE_DIR, PNPM_HOME/store, or the platform store | v10 and v11 content-addressed files. Projects, indexes, and logs stay outside this scope. |
| pip | PIP_CACHE_DIR or the platform cache | The versioned http-v2 cache and wheels directory. |
| uv | UV_CACHE_DIR or the platform cache | Extracted packages under archive-v0. Installed environments stay outside the measurement. |
| Cargo | CARGO_HOME or the user Cargo directory | Registry archives and unpacked sources. Git databases, binaries and configuration stay outside these scopes. |
| rustup | RUSTUP_HOME or the user rustup directory | Installed toolchains, with a regular compiler in a supported toolchain layout. Informational. |
| Go | GOCACHE or the platform go-build directory | Compiler cache identified by its README and trim marker. |
| Android SDK | ANDROID_HOME or ANDROID_SDK_ROOT | SDK platforms and build tools verified by regular SDK metadata and android.jar or aapt2. Informational. |

Overrides are limited to known environment variables. Relative or inaccessible paths are omitted. Configuration files, package manager commands, authentication settings and registry tokens are outside discovery. A custom location set only through a configuration file or invocation flag may be absent.

Sources: [Bun global cache](https://bun.com/docs/pm/global-cache) · [npm cache](https://docs.npmjs.com/cli/commands/npm-cache) · [pnpm settings](https://pnpm.io/settings) · [pip caching](https://pip.pypa.io/en/stable/topics/caching/) · [uv cache](https://docs.astral.sh/uv/concepts/cache/) · [Cargo home](https://doc.rust-lang.org/cargo/guide/cargo-home.html) · [rustup environment variables](https://rust-lang.github.io/rustup/environment-variables.html) · [Go build cache](https://pkg.go.dev/cmd/go#hdr-Build_and_test_caching) · [Android environment variables](https://developer.android.com/tools/variables)

Bun 1.3.5 produced the cache for is-number 7.0.0 and @types/node 20.0.0 from a disposable local project. The qualification checks both package path shapes and independently sums the files. Cloud used npm pack and cache add on an authored package, pnpm 11.25 to install the same local tarball, pip to download the public packaging 25.0 wheel into a fresh HTTP cache and build a wheel for six 1.17.0 in a separate wheel cache, uv 0.13.9 to provision Meson and Ninja in a fresh cache, and Go 1.27.4 to compile a disposable program with its own build cache. A separate Cargo home downloaded and compiled itoa 1.0.19 to qualify registry archives and unpacked sources. Tests also exercise synthetic path, hard-link and exclusion cases. Qt, Android Studio, Flutter, Unity, Unreal, and Xcode are outside this catalog. Android observations are limited to the two documented SDK folder shapes. Cloud verified the publisher-listed checksums for Google's Android 35 platform revision 2 and Linux Build Tools 35.0.0 archives, extracted them into a disposable SDK root, and measured both layouts. The tests did not build an Android app or qualify Gradle Plugin output. [Google SDK repository metadata](https://dl.google.com/android/repository/repository2-3.xml)

## Measurements and safety

The walker reads filesystem metadata and reports counts and top-level locations. Private child names, package contents and configuration contents stay outside the report. Known sensitive filenames and directories, configured exclusions and protection preferences are skipped. Links, junctions, placeholders, special files and mount boundaries are excluded. Linux uses native mount IDs, opens directories without following the final component, and measures children through the held directory descriptors. Measurement refuses known network and FUSE filesystem types. Windows checks local drive type, uses the volume GUID, and keeps native directory guards open. macOS compares filesystem devices and requires a local mount flag. Its traversal uses path-based directory enumeration. Catalog checks may query metadata for an explicitly configured path before the filesystem is classified. Filesystem supervision and remote mount coverage vary by platform. Unreadable entries mark a measurement incomplete. Paths can change during a scan, so observations describe the measured interval.

Per-location logical bytes add file lengths for the paths inspected. Repeated hard links in the selected set are attributed once to the first root in deterministic order. Overlapping roots are represented as covered by another selection. A file shared with another project can still appear in a separate project inventory. Project and developer storage totals are displayed independently. Sparse allocation, compression, reflinks, filesystem metadata and external hard links can make allocated or recoverable disk space different from either observation. SDKs, installed toolchains and shared stores confer no review or execution capability.

## Deferred integrations

Yarn, Poetry, Gradle and Maven user caches, NuGet, Composer, Pub, Ruby/Bundler, Go module sources, Android emulator storage and custom Android SDK components need separately qualified location and ownership rules. Local dependencies can be active or privately authored.

Container storage is a separate, explicitly measured domain in the Linux desktop app. It uses a read-only request to a supported local Docker Engine and displays daemon-reported categories independently. [Container storage guide](container-storage.md)

## History and exports

The History option is off by default. Saved measurements are labeled Developer storage, with location summaries, rules and scope. Comparison requires complete measurements from the same domain, selected roots and observed identities, versions, exclusions and protection preferences. A cancelled measurement stays out of history and exports.

Project JSON remains `logical_artifact_inventory`. Developer Storage JSON uses `developer_storage_inventory` and adds observations under `inventory.storage`. CSV shares the existing headers and uses `developer_storage_scan` and `storage_location` records. In Developer Storage the summary is deduplicated across the selected set, with per-location path totals and repeated-link bytes recorded separately. The root paths in these reports can identify a user's working environment.

Storage Insights groups observed logical bytes by tool and ownership using the same hard-link attribution as the original measurement. It keeps saved global comparisons and project-local comparisons separate. [Evidence and ranking method](storage-insights.md)
