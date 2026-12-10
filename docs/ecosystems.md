# Ecosystem coverage and evidence

## Discovery before Sprint 5

The scanner already recognized the following project-local layouts.

| Ecosystem | Project context | Previously recognized artifacts |
| --- | --- | --- |
| Node.js | `package.json` | `node_modules` with npm, pnpm or Yarn node-modules markers, plus marked Next.js and Nuxt build output |
| Python | `pyproject.toml`, `setup.py`, `setup.cfg`, or `requirements.txt` | Marked virtual environments, pytest cache and CPython bytecode paired with nearby source |
| Go | `go.mod` | `vendor` with `modules.txt` |
| Rust | `Cargo.toml` | `target` with compiler metadata or a cache tag |
| CMake | `CMakeLists.txt` | Conventional build directories with `CMakeCache.txt` and `CMakeFiles/` |
| Godot | `project.godot` | `.godot` with `.gdignore` and `imported/` |
| .NET | C#, F# or VB project file | Marked `obj` and `bin` output |
| Maven | `pom.xml` | Marked `target` output |
| Gradle | `build.gradle` or `build.gradle.kts` | `build` with classes or generated outputs |

The scanner works from regular project manifests and tool evidence. Inventory traversal stays within selected roots and skips filesystem links, reparse points, exclusions, special files and protected system paths. The scanner inspects enclosing paths for links and Git boundaries. On Unix it also checks volume boundaries. The Git index, repository boundaries, protection preferences and incomplete measurements can block dry-run review.

## Sprint 5 additions

Every rule below starts at **Review required**. File lengths include local edits observed in a matched directory. Repository and filesystem protection take precedence.

| Artifact | Required project context and evidence | Regeneration and scope |
| --- | --- | --- |
| Dart Pub `.dart_tool` | Regular `pubspec.yaml`. Both `package_config.json` and `package_graph.json` must be regular files. | Run `dart pub get` or `flutter pub get` with the original SDK and dependencies. Pub metadata is reported under Dart. Review other state stored in the same directory. |
| Composer `vendor` | Regular `composer.json`. Requires `vendor/autoload.php`, `vendor/composer/installed.json` and `vendor/composer/autoload_real.php`. | Run `composer install` with the original lockfile, PHP extensions and package sources. Preserve local dependency changes. The rule covers the default vendor location. |
| Gradle `.gradle` | Regular `build.gradle` or `build.gradle.kts`. Requires `buildOutputCleanup/cache.properties` and `buildOutputCleanup/outputFiles.bin`. | Rerun the matching tasks with the original wrapper, JDK and dependencies. Stop active builds before inspecting the cache. The rule covers project-local state from a build that wrote its output index. |
| Ruff `.ruff_cache` | A supported Python manifest, a standard `CACHEDIR.TAG` signature and Ruff's generated `.gitignore` header. | Run Ruff with the original version and configuration. Review any local additions. |
| mypy `.mypy_cache` | A supported Python manifest, a standard `CACHEDIR.TAG` signature and mypy's generated `.gitignore` header. | Run mypy with the original Python environment, plugins and configuration. The rule uses the cache tags across internal storage layouts. |

Dart Pub, Composer, Gradle, Ruff and mypy generated the evidence used in the tests. The scanner checks each component of a nested marker path and reads only a bounded first line for Python cache signatures. If separate rules match a single directory, such as Go and PHP sharing `vendor`, the scanner measures it once, attributes its bytes to **Mixed evidence**, and protects it from review planning. See [fixture provenance](../crates/stackrinse-core/tests/fixtures/ecosystem-markers/README.md) and the [mixed benchmark](../benchmarks/README.md).

## Investigated and deferred

| Area | Scope and evidence gap |
| --- | --- |
| Flutter-specific output | Pub metadata qualifies through the Dart rule. Flutter build, plugin and platform output need fixtures from a full Flutter SDK and rules that distinguish generated platform files from editable application sources. [Flutter CLI](https://docs.flutter.dev/reference/flutter-cli) |
| Android-specific output | Gradle output and local caches can qualify through the Gradle rules. SDK-specific caches and Android module outputs need fixtures across Android Gradle Plugin versions. Packaged APKs and AABs can be important deliverables. [Android build structure](https://developer.android.com/build/android-build-structure) |
| Unity | The Asset Database distinguishes source assets from imported state. Reliable `Library` coverage needs editor-generated fixtures and evidence for import databases across versions. [Unity Asset Database](https://docs.unity.com/en-us/engine/6000.6/manual/assets-and-media/asset-database) |
| Unreal Engine | `Saved` includes local state and potentially valuable work. Intermediate and derived data need project-local fixtures with reliable ownership evidence. [Unreal directory structure](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-directory-structure) |
| Xcode and custom SwiftPM paths | The default SwiftPM build is covered below. Xcode DerivedData and custom build paths need further qualification. Archives can be release artifacts. [SwiftPM](https://www.swift.org/getting-started/cli-swiftpm/) · [Xcode distribution](https://developer.apple.com/documentation/xcode/distributing-your-app-for-beta-testing-and-releases) |
| Ruby / Bundler | Bundler install paths are configurable and can be shared. A future rule needs current project-local bundle evidence across Ruby versions and configurations. [Bundler configuration](https://bundler.io/man/bundle-config.1.html) |
| Bun and Yarn PnP | The tested isolated Bun install produced links and no stable install marker suitable for this rule set. A lockfile records dependency resolution, while Yarn PnP archives can be intentionally checked in for Zero-Installs. [Bun isolated installs](https://bun.com/docs/pm/isolated-installs) · [Yarn cache](https://yarnpkg.com/features/caching) |
| Other build systems | In-place Ninja builds can share source and output directories. Meson-generated Ninja trees qualify through the dedicated rule below. Other generators and directory layouts still need producer fixtures. |

## Recoverable cleanup

Start with a separately reviewed authorization design for one platform and one narrowly defined artifact class. Use fresh evidence, stable file and volume identities, and operation-time checks of ancestors, repository state, mixed or locally modified content, and exclusions. Record intent before any mutation and verify recovery through interruption and restart. Exercise replacement races, locked files, links, partial failures, and recovery on disposable volumes. Keep logical inventory and confirmed physical recovery as separate measurements.

## Stage 4 coverage matrix

| Area | Status | Evidence and qualification boundary |
| --- | --- | --- |
| Godot 4 | Supported with tighter protection | Godot 4.7.2 generated the existing editor cache markers during headless imports of a populated project and an empty project. Even the empty project produced editor-local metadata. The enclosing cache remains read-only evidence for manual review. Export credential files protect the enclosing artifact and are left outside measurement. Export presets and packaged builds stay outside the rule. [Godot exporting projects](https://docs.godotengine.org/en/stable/tutorials/export/exporting_projects.html) |
| Meson and Ninja | Supported for Meson-generated Ninja builds | A direct child named build, builddir, or meson-build requires a sibling meson.build and Meson core data, introspection data, and generated Ninja input. A Cloud fixture configured and compiled a C executable with Meson and Ninja. Standalone Ninja and arbitrary build directory names are deferred. [Running Meson](https://mesonbuild.com/Running-Meson.html) |
| SwiftPM | Supported for conventional .build | Package.swift plus build.db, workspace-state.json, and debug.yaml identifies the default build. CI generates a dependency-free package on macOS and verifies discovery. Links and incomplete measurements keep their existing protection. [SwiftPM CLI](https://www.swift.org/getting-started/cli-swiftpm/) |
| Unity and Unreal | Deferred | Representative editor-generated Unity and Unreal trees were unavailable. Library, Bee, import and shader caches, Temp, Intermediate, DDC and mixed Saved directories do not qualify by name. |
| Flutter and Android Gradle Plugin | Partial | Dart Pub and Gradle rules cover applicable project metadata and build state. Developer Storage separately recognizes shipped Android SDK platforms and build tools. Flutter bundles, platform source, AGP native builds, APKs and AABs need separate producer fixtures and ownership checks. |
| Xcode, Bundler, Bun isolated installs, Yarn PnP | Deferred | SwiftPM does not qualify Xcode DerivedData or release archives. Shared or editable installs and intentionally tracked Yarn Zero-Install data need separate contracts. |

| Global developer storage | Supported as informational observations | Known npm, pnpm, pip, uv, Cargo and Go caches, shared dependencies, Rust toolchains and two Android SDK layouts. Location scope, evidence, and accounting are documented separately. [Developer Storage](developer-storage.md) |
| Docker and BuildKit | Deferred | A verified local endpoint, isolated daemon data and shared-layer accounting are prerequisites. |

Discovery rule version 3 separates new project inventories from version 2 in comparisons. Meson and SwiftPM candidates start at Review required. Their output can contain editable sources and unpublished deliverables.
