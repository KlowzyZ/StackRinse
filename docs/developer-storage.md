# Developer storage

Open Developer Storage from the workbench to list recognized locations. The catalog checks supported paths and marker types. Select rows and choose Measure selected to walk only those trees. The four project scan modes remain available through New scan. On the CLI, storage lists the catalog and storage --measure ID explicitly measures a listed location.

## Locations and provenance

| Tool | Configured location | Portion inventoried |
| --- | --- | --- |
| npm | npm_config_cache or NPM_CONFIG_CACHE, otherwise the npm platform default | Content objects under _cacache/content-v2 with its sha512 directory. |
| pnpm | npm_config_store_dir, NPM_CONFIG_STORE_DIR, PNPM_HOME/store, or the platform store | v10 and v11 content-addressed files. Projects, indexes, and logs stay outside this scope. |
| pip | PIP_CACHE_DIR or the platform cache | The versioned http-v2 cache and wheels directory. |
| uv | UV_CACHE_DIR or the platform cache | Extracted packages under archive-v0. Installed environments stay outside the measurement. |
| Cargo | CARGO_HOME or the user Cargo directory | Registry archives and unpacked sources. Git databases, binaries and configuration stay outside these scopes. |
| rustup | RUSTUP_HOME or the user rustup directory | Installed toolchains, with a regular compiler in a supported toolchain layout. Informational. |
| Go | GOCACHE or the platform go-build directory | Compiler cache identified by its README and trim marker. |
| Android SDK | ANDROID_HOME or ANDROID_SDK_ROOT | SDK platforms and build tools verified by regular SDK metadata and android.jar or aapt2. Informational. |

Overrides are limited to known environment variables. Relative or inaccessible paths are omitted. Configuration files, package manager commands, authentication settings and registry tokens are outside discovery. A custom location set only through a configuration file or invocation flag may be absent.

Sources: [npm cache](https://docs.npmjs.com/cli/commands/npm-cache) · [pnpm settings](https://pnpm.io/settings) · [pip caching](https://pip.pypa.io/en/stable/topics/caching/) · [uv cache](https://docs.astral.sh/uv/concepts/cache/) · [Cargo home](https://doc.rust-lang.org/cargo/guide/cargo-home.html) · [rustup environment variables](https://rust-lang.github.io/rustup/environment-variables.html) · [Go build cache](https://pkg.go.dev/cmd/go#hdr-Build_and_test_caching) · [Android environment variables](https://developer.android.com/tools/variables)

Cloud used npm pack and cache add on an authored package, pnpm 11.25 to install the same local tarball, pip to download the public packaging 25.0 wheel into a fresh HTTP cache, uv 0.13.9 to provision Meson and Ninja in a fresh cache, and Go 1.27.4 to compile a disposable program with its own build cache. Tests also exercise synthetic path, hard-link and exclusion cases. Qt, Android Studio, Flutter, Unity, Unreal, and Xcode are outside this catalog. Android observations are limited to the two documented SDK folder shapes.

## Measurements and safety

The walker reads filesystem metadata and reports counts and top-level locations. Private child names, package contents and configuration contents stay outside the report. Known sensitive filenames and directories, configured exclusions and protection preferences are skipped. Links, junctions, placeholders, special files and mount boundaries are excluded. Linux uses the native mount ID, Windows uses local volume identity and guarded directories, and macOS compares filesystem devices. Unreadable entries mark a measurement incomplete. Paths can change during a scan, so observations describe the measured interval.

Per-location logical bytes add file lengths for the paths inspected. Repeated hard links in the selected set are attributed once to the first root in deterministic order. Overlapping roots are represented as covered by another selection. A file shared with another project can still appear in a separate project inventory. Project and developer storage totals are displayed independently. Sparse allocation, compression, reflinks, filesystem metadata and external hard links can make allocated or recoverable disk space different from either observation. SDKs, installed toolchains and shared stores confer no review or execution capability.

## Deferred integrations

Yarn, Bun, Poetry, Gradle and Maven user caches, NuGet, Composer, Pub, Ruby/Bundler, Go module sources, Android emulator storage and custom Android SDK components need separately qualified location and ownership rules. Local dependencies can be active or privately authored.

Docker is deferred. A future explicit integration should use a verified local endpoint and fixed, read-only, timeout-controlled requests for image, container, build-cache and volume summaries. It needs disposable daemon fixtures, shared-layer accounting, a scope review and local-endpoint verification without trusting Docker context or ambient remote-host settings. A daemon's storage directory and managed volumes stay outside filesystem interpretation. [Docker disk usage](https://docs.docker.com/reference/cli/docker/system/df/)
