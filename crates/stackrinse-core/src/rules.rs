use crate::vaults::Directory;
use crate::{policy, Cost, ScanOptions};
use std::{
    borrow::Cow,
    ffi::OsStr,
    fs,
    io::{self, Read},
    path::Path,
    time::UNIX_EPOCH,
};

pub enum Evidence {
    Any(&'static [&'static str]),
    All(&'static [&'static str]),
    TaggedCache {
        tool: &'static str,
        creator_line: &'static [u8],
    },
    PythonBytecode,
}

pub struct Rule {
    pub ecosystem: &'static str,
    pub names: &'static [&'static str],
    pub evidence: Evidence,
    pub category: &'static str,
    pub rebuild: &'static str,
    pub cost: Cost,
    /// Safe-tier rules regenerate without local work. Check-tier rules can hold
    /// local edits (vendored patches, virtual environments, configured builds).
    pub safe: bool,
}
impl Rule {
    /// `node_modules` is offered even without a package-manager marker.
    pub fn unmarked_allowed(&self) -> bool {
        self.names == ["node_modules"]
    }
    pub fn matches_directory(&self, name: &str) -> bool {
        self.names.iter().any(|expected| {
            name == *expected || (cfg!(windows) && name.eq_ignore_ascii_case(expected))
        })
    }
}

/// Folders that never contain the person's own projects. Searching them
/// would report every installed package as a project.
pub fn never_descend(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let named =
        |expected: &str| name == expected || (cfg!(windows) && name.eq_ignore_ascii_case(expected));
    named("node_modules")
        || ((named(".venv") || named("venv"))
            && fs::symlink_metadata(path.join("pyvenv.cfg")).is_ok())
}

/// Does this folder directly hold a project manifest such as Cargo.toml?
pub fn holds_manifest(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_str().and_then(manifest).is_some())
    })
}

const fn rule(
    ecosystem: &'static str,
    names: &'static [&'static str],
    evidence: Evidence,
    category: &'static str,
    rebuild: &'static str,
    cost: Cost,
) -> Rule {
    Rule {
        ecosystem,
        names,
        evidence,
        category,
        rebuild,
        cost,
        safe: true,
    }
}

const fn check(
    ecosystem: &'static str,
    names: &'static [&'static str],
    evidence: Evidence,
    category: &'static str,
    rebuild: &'static str,
    cost: Cost,
) -> Rule {
    Rule {
        safe: false,
        ..rule(ecosystem, names, evidence, category, rebuild, cost)
    }
}
pub const PYTHON_BYTECODE: Rule = rule(
    "Python",
    &["__pycache__"],
    Evidence::PythonBytecode,
    "Compiler caches",
    "Python recreates bytecode when the corresponding source modules are imported.",
    Cost::Low,
);

pub const RULES: &[Rule] = &[
    rule("Node.js", &[".vite"], Evidence::Any(&["deps/_metadata.json", "_metadata.json"]), "Build caches", "Restart Vite to optimize dependencies again.", Cost::Low),
    check("Node.js", &[".turbo"], Evidence::Any(&["cache/", "daemon/", "runs/"]), "Build caches", "Run Turbo again. Inspect cached task outputs and logs first.", Cost::Medium),
    check("Node.js", &[".output"], Evidence::All(&["nitro.json", "server/"]), "Build outputs", "Rebuild Nuxt and save any deployment bundle first.", Cost::High),
    check("Dart", &["build"], Evidence::Any(&["flutter_assets/", "app/outputs/", "native_assets/", "web/flutter.js"]), "Build outputs", "Run flutter build again. Save unpublished app packages first.", Cost::High),
    check("Unity", &["Library"], Evidence::Any(&["ArtifactDB", "SourceAssetDB", "ScriptAssemblies/"]), "Editor caches", "Close Unity and reopen the project to reimport assets. Preserve local editor state.", Cost::High),
    check("Unreal Engine", &["Intermediate"], Evidence::Any(&["Build/", "ProjectFiles/"]), "Build outputs", "Regenerate project files and rebuild with Unreal Engine.", Cost::High),
    check("Unreal Engine", &["DerivedDataCache"], Evidence::Any(&["Boot.ddc", "Compressed.ddp", "Buckets/"]), "Editor caches", "Reopen the project to regenerate derived assets and shaders.", Cost::High),
    check("Meson", &["build", "builddir", "meson-build"], Evidence::All(&["meson-private/coredata.dat", "meson-info/meson-info.json", "build.ninja"]), "Build outputs", "Configure Meson and rebuild with the original toolchain and options. Preserve local edits and unpublished deliverables.", Cost::High),
    check("SwiftPM", &[".build"], Evidence::All(&["build.db", "workspace-state.json", "debug.yaml"]), "Build outputs", "Use swift build with the original Swift toolchain, configuration and resolved dependencies. Fetching remote dependencies or recompiling modules may be required. Preserve editable checkouts.", Cost::High),
    check("Godot", &[".godot"], Evidence::All(&[".gdignore", "imported/"]), "Editor caches", "Open the project in Godot to regenerate imports and cache data. Review editor-local state before rebuilding.", Cost::Medium),
    check("Go", &["vendor"], Evidence::Any(&["modules.txt"]), "Dependencies", "Regenerate vendored dependencies with the project’s Go toolchain and module sources. Keep local vendor patches before rebuilding.", Cost::High),
    check("CMake", &["build", "cmake-build-debug", "cmake-build-release"], Evidence::All(&["CMakeCache.txt", "CMakeFiles/"]), "Build outputs", "Reconfigure with the original CMake generator, toolchain and options, then rebuild. Local cache settings and custom outputs may be unique.", Cost::High),
    rule("Node.js", &["node_modules"], Evidence::Any(&[".package-lock.json", ".modules.yaml", ".yarn-state.yml", ".yarn-integrity", ".bun/"]), "Dependencies", "Use the original Node.js version and package manager. A matching lockfile can preserve resolution; registries or local dependency sources may still be needed. Preserve editable dependencies and local package changes.", Cost::High),
    check("Node.js", &[".next"], Evidence::Any(&["BUILD_ID", "build-manifest.json", "server/"]), "Build outputs", "The next Next.js build recreates its output.", Cost::Medium),
    rule("Node.js", &[".nuxt"], Evidence::Any(&["tsconfig.json", "nuxt.d.ts"]), "Build outputs", "Nuxt regenerates types and build metadata.", Cost::Medium),
    rule("Rust", &["target"], Evidence::Any(&[".rustc_info.json", "CACHEDIR.TAG"]), "Build outputs", "Use the original Rust toolchain, target, features and Cargo build profile. A build may compile dependencies and fetch unavailable sources. Preserve custom outputs.", Cost::High),
    check("Python", &[".venv", "venv"], Evidence::Any(&["pyvenv.cfg"]), "Virtual environments", "Recreate the environment and reinstall its packages. Manually installed packages may be difficult to reproduce.", Cost::High),
    rule("Python", &[".pytest_cache"], Evidence::Any(&["CACHEDIR.TAG"]), "Test caches", "pytest recreates cache entries. Last-failed and local plugin state may be lost.", Cost::Low),
    rule("Dart", &[".dart_tool"], Evidence::All(&["package_config.json", "package_graph.json"]), "Tooling metadata", "Run dart pub get (or flutter pub get for a Flutter project) with the original SDK and dependencies. Review other tools’ local state in .dart_tool.", Cost::Medium),
    check("PHP", &["vendor"], Evidence::All(&["autoload.php", "composer/installed.json", "composer/autoload_real.php"]), "Dependencies", "Run composer install with the original lockfile, PHP version, extensions and available package sources. Preserve local dependency edits and patches.", Cost::High),
    rule("Python", &[".ruff_cache"], Evidence::TaggedCache { tool: "Ruff", creator_line: b"# Automatically created by ruff." }, "Analysis caches", "Run Ruff again with the original version and configuration. Review any files added to the cache by hand.", Cost::Low),
    rule("Python", &[".mypy_cache"], Evidence::TaggedCache { tool: "mypy", creator_line: b"# Automatically created by mypy" }, "Analysis caches", "Run mypy with the original Python environment, plugins and configuration. Incremental type-checking results are recreated.", Cost::Low),
    PYTHON_BYTECODE,
    rule(".NET", &["obj"], Evidence::Any(&["project.assets.json"]), "Build outputs", "Restore NuGet packages and rebuild intermediate files.", Cost::Medium),
    check(".NET", &["bin"], Evidence::Any(&["Debug/", "Release/"]), "Build outputs", "Rebuild the project. Unpublished binaries or manually copied files may be present.", Cost::Medium),
    check("Maven", &["target"], Evidence::Any(&["classes/", "maven-status/"]), "Build outputs", "Run the Maven build to recreate compiled classes and packages.", Cost::Medium),
    check("Gradle", &["build"], Evidence::Any(&["classes/", "generated/", "intermediates/", "outputs/apk/", "outputs/bundle/"]), "Build outputs", "Run the Gradle build to regenerate classes and outputs.", Cost::Medium),
    rule("Gradle", &[".gradle"], Evidence::All(&["buildOutputCleanup/cache.properties", "buildOutputCleanup/outputFiles.bin"]), "Build caches", "Run the same Gradle tasks with the original wrapper, JDK and dependencies. Stop active builds before inspecting local cache state.", Cost::Medium),
];

fn manifest(name: &str) -> Option<&'static str> {
    match name {
        _ if name.ends_with(".uproject") => Some("Unreal Engine"),
        "package.json" => Some("Node.js"),
        "pyproject.toml" | "setup.py" | "setup.cfg" | "requirements.txt" => Some("Python"),
        "go.mod" => Some("Go"),
        "pubspec.yaml" => Some("Dart"),
        "composer.json" => Some("PHP"),
        "project.godot" => Some("Godot"),
        "CMakeLists.txt" => Some("CMake"),
        "Cargo.toml" => Some("Rust"),
        "meson.build" => Some("Meson"),
        "Package.swift" => Some("SwiftPM"),
        "pom.xml" => Some("Maven"),
        "build.gradle" | "build.gradle.kts" => Some("Gradle"),
        _ if [".csproj", ".fsproj", ".vbproj"]
            .iter()
            .any(|ext| name.ends_with(ext)) =>
        {
            Some(".NET")
        }
        _ => None,
    }
}

#[derive(Default)]
pub struct ProjectEvidence {
    ecosystems: Vec<String>,
    latest: Option<u64>,
    lockfiles: Vec<&'static str>,
}

impl ProjectEvidence {
    pub fn record(&mut self, entry: &fs::DirEntry, options: &ScanOptions) -> io::Result<()> {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Ok(());
        };
        let eco = manifest(name);
        let lockfile = match name {
            "Cargo.lock" => Some("Cargo.lock"),
            "package-lock.json" => Some("package-lock.json"),
            "npm-shrinkwrap.json" => Some("npm-shrinkwrap.json"),
            "pnpm-lock.yaml" => Some("pnpm-lock.yaml"),
            "yarn.lock" => Some("yarn.lock"),
            "bun.lock" => Some("bun.lock"),
            "bun.lockb" => Some("bun.lockb"),
            "uv.lock" => Some("uv.lock"),
            "poetry.lock" => Some("poetry.lock"),
            "composer.lock" => Some("composer.lock"),
            "pubspec.lock" => Some("pubspec.lock"),
            "go.sum" => Some("go.sum"),
            "Package.resolved" => Some("Package.resolved"),
            "packages.lock.json" => Some("packages.lock.json"),
            "gradle.lockfile" => Some("gradle.lockfile"),
            _ => None,
        };
        if (eco.is_none() && lockfile.is_none()) || policy::excluded(&entry.path(), options) {
            return Ok(());
        }
        // DirEntry::metadata inspects the entry without following a symbolic link.
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            // Optional guidance must not change project inventory completeness.
            Err(_) if eco.is_none() => return Ok(()),
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{}: {error}", entry.path().display()),
                ))
            }
        };
        if !policy::linked(&meta) && meta.is_file() {
            if let Some(lockfile) = lockfile {
                self.lockfiles.push(lockfile);
            }
            let Some(eco) = eco else { return Ok(()) };
            if !self.ecosystems.iter().any(|s| s == eco) {
                self.ecosystems.push(eco.to_owned());
            }
            self.latest = self.latest.max(
                meta.modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs()),
            );
        }
        Ok(())
    }

    pub fn unity(
        &mut self,
        root: &Path,
        options: &ScanOptions,
        volume: &fs::Metadata,
        directory: impl Fn(&Path) -> io::Result<Directory>,
    ) {
        if [
            "ProjectSettings/ProjectVersion.txt",
            "Assets/",
            "Packages/manifest.json",
        ]
        .iter()
        .all(|part| marker_present(root, part, options, volume, &directory).unwrap_or(false))
        {
            self.ecosystems.push("Unity".into());
            self.latest = self.latest.max(
                fs::symlink_metadata(root.join("ProjectSettings/ProjectVersion.txt"))
                    .ok()
                    .and_then(|m| m.modified().ok()?.duration_since(UNIX_EPOCH).ok())
                    .map(|t| t.as_secs()),
            );
        }
    }

    pub fn finish(mut self) -> (Vec<String>, Option<u64>, Vec<&'static str>) {
        self.ecosystems.sort();
        self.lockfiles.sort_unstable();
        (self.ecosystems, self.latest, self.lockfiles)
    }
}

fn metadata_if_present(path: &Path) -> io::Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!("{}: {error}", path.display()),
        )),
    }
}

/// Directory markers carry a trailing slash. Check each nested component
/// before probing its child so linked, excluded and mounted paths provide no evidence.
fn marker_present(
    artifact: &Path,
    marker: &str,
    options: &ScanOptions,
    volume: &fs::Metadata,
    directory: &impl Fn(&Path) -> io::Result<Directory>,
) -> io::Result<bool> {
    let mut guards = Vec::new();
    let mut path = artifact.to_path_buf();
    let mut parts = marker.trim_end_matches('/').split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if policy::excluded(&path, options) {
            return Ok(false);
        }
        let Some(meta) = metadata_if_present(&path)? else {
            return Ok(false);
        };
        let expect_directory = parts.peek().is_some() || marker.ends_with('/');
        if policy::linked(&meta)
            || policy::other_volume(volume, &meta)
            || if expect_directory {
                !meta.is_dir()
            } else {
                !meta.is_file()
            }
        {
            return Ok(false);
        }
        if expect_directory {
            match directory(&path)? {
                Directory::Vault => return Ok(false),
                Directory::Open(pinned) => guards.extend(pinned),
            }
        }
    }
    Ok(true)
}

const CACHE_TAG: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";

fn first_line_matches(path: &Path, signature: &[u8], volume: &fs::Metadata) -> io::Result<bool> {
    let read = || {
        let _guard = path
            .parent()
            .map(crate::volumes::pin_drive_directory)
            .transpose()?;
        #[cfg(windows)]
        if fs::symlink_metadata(path).is_ok_and(|meta| policy::linked(&meta)) {
            return Ok(false);
        }
        let mut open = fs::OpenOptions::new();
        open.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
            };
            open.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL);
        }
        let file = open.open(path)?;
        let meta = file.metadata()?;
        if policy::linked(&meta) || !meta.is_file() || policy::other_volume(volume, &meta) {
            return Ok(false);
        }
        // A small fixed read is enough to prove the tool signature.
        let limit = signature.len() + 2;
        let mut header = Vec::with_capacity(limit);
        file.take(limit as u64).read_to_end(&mut header)?;
        let line = header
            .split(|&byte| byte == b'\n')
            .next()
            .unwrap_or_default();
        Ok(line.strip_suffix(b"\r").unwrap_or(line) == signature)
    };
    read().map_err(|error: io::Error| {
        io::Error::new(error.kind(), format!("{}: {error}", path.display()))
    })
}

pub fn matched_marker(
    artifact: &Path,
    rule: &Rule,
    options: &ScanOptions,
    volume: &fs::Metadata,
    directory: impl Fn(&Path) -> io::Result<Directory>,
) -> io::Result<Option<Cow<'static, str>>> {
    let Directory::Open(_guard) = directory(artifact)? else {
        return Ok(None);
    };
    let present = |marker| marker_present(artifact, marker, options, volume, &directory);
    let matched = match rule.evidence {
        Evidence::Any(markers) => {
            let mut matched = None;
            for &marker in markers {
                if present(marker)? {
                    matched = Some(Cow::Borrowed(marker));
                    break;
                }
            }
            matched
        }
        Evidence::All(markers) => {
            for marker in markers {
                if !present(marker)? {
                    return Ok(None);
                }
            }
            Some(Cow::Owned(markers.join(" and ")))
        }
        Evidence::TaggedCache { tool, creator_line } => {
            if !present("CACHEDIR.TAG")?
                || !present(".gitignore")?
                || !first_line_matches(&artifact.join("CACHEDIR.TAG"), CACHE_TAG, volume)?
                || !first_line_matches(&artifact.join(".gitignore"), creator_line, volume)?
            {
                return Ok(None);
            }
            Some(Cow::Owned(format!(
                "cache tag and {tool}-generated .gitignore"
            )))
        }
        Evidence::PythonBytecode => None,
    };
    // A build output may instead be a CMake source project configured in place.
    if matched.is_some()
        && rule.category == "Build outputs"
        && metadata_if_present(&artifact.join("CMakeLists.txt"))?.is_some()
    {
        return Ok(None);
    }
    Ok(matched)
}

pub fn bytecode_source(file: &Path, project: &Path) -> bool {
    let Some(name) = file.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let Some((module, suffix)) = name.split_once(".cpython-") else {
        return false;
    };
    let Some(version) = suffix.strip_suffix(".pyc") else {
        return false;
    };
    !module.is_empty()
        && !version.is_empty()
        && version.bytes().all(|b| b.is_ascii_digit())
        && fs::symlink_metadata(project.join(format!("{module}.py")))
            .is_ok_and(|m| !policy::linked(&m) && m.is_file())
}

pub(crate) fn ignore_mentions(path: &Path, name: &str) -> bool {
    let mut open = fs::OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
        };
        open.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL);
    }
    let Ok(file) = open.open(path) else {
        return false;
    };
    let mut text = String::new();
    file.metadata()
        .is_ok_and(|m| m.is_file() && !policy::linked(&m))
        && file.take(65536).read_to_string(&mut text).is_ok()
        && text.lines().any(|line| line.trim_matches('/') == name)
}
