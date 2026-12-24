# Project artifacts

Discovery rules v5 pair project evidence with generated files. These are typical classifications. Incomplete inspection, tracked content, protected paths, credentials, exclusions or conflicting evidence can keep an entire folder out of cleanup. Simple matching entries in a sibling `.gitignore` provide context only. StackRinse does not evaluate the full ignore language.

| Project | Evidence and treatment |
| --- | --- |
| npm, pnpm, Yarn and Bun | A package manifest and an installation marker such as `.package-lock.json`, `.modules.yaml`, `.yarn-integrity`, `.yarn-state.yml` or `.bun/` identify generated `node_modules`. Unmarked installations and links outside the project require Check. Preserve edits to installed packages. |
| Next.js, Nuxt, Vite and Turbo | Inspect `.next`, Nitro `.output` and `.turbo` before recycling. Marked `.nuxt` metadata and `.vite` dependency caches can be Safe. Vite caches inside dependencies count once with their parent. Generic `dist` directories stay outside these rules. |
| Python | Matched CPython bytecode, pytest caches and tool-tagged Ruff and mypy caches can be Safe. Virtual environments with `pyvenv.cfg` require Check. Unmatched bytecode is Kept. |
| Rust | Cargo metadata identifies `target`. Debug builds can be Safe. Release, packaged or unexpected top-level output needs Check. |
| .NET | Project files and NuGet assets identify `obj`. Review `bin` builds before recycling. |
| Java, Kotlin and Android | Maven `target` and Gradle `build` with compiler or Android output markers require Check. Marked local `.gradle` build caches can be Safe. |
| Flutter and Dart | Package metadata identifies `.dart_tool`. Check Flutter `build` outputs for unpublished applications. |
| Unity | Project settings, assets and package manifest identify the project. Review `Library` with generated databases or script assemblies. |
| Unreal Engine | A `.uproject` and generated markers identify `Intermediate` and `DerivedDataCache` for Check. `Saved`, `Content` and `Binaries` stay outside these rules. |
| Godot | Review `.godot` with `.gdignore` and imported data. Export credentials block cleanup. |
| Other tools | Go and Composer vendor trees, SwiftPM `.build`, Meson and CMake build trees require Check. |

Safe means there is evidence of regeneration. It cannot guarantee the original toolchain, network access, build inputs or local edits are available. Protect projects that contain irreplaceable files.
