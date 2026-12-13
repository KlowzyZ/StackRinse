use super::{DeveloperLocation, StorageClass, StorageKey};
use crate::vaults::{Directory, Vaults};
use std::{
    env,
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
};

struct LocationInput {
    path: PathBuf,
    provenance: String,
}

fn resolve(
    read: &impl Fn(&str) -> Option<OsString>,
    overrides: &[&str],
    fallback: Option<PathBuf>,
) -> Option<LocationInput> {
    for &key in overrides {
        if let Some(value) = read(key).filter(|value| !value.is_empty()) {
            let path = PathBuf::from(value);
            return path.is_absolute().then(|| LocationInput {
                path,
                provenance: key.into(),
            });
        }
    }
    fallback.map(|path| LocationInput {
        path,
        provenance: "Platform default".into(),
    })
}

struct Section {
    id: &'static str,
    tool: &'static str,
    label: &'static str,
    class: StorageClass,
    path: &'static str,
    evidence: &'static str,
}

impl Section {
    fn locate(&self, base: &LocationInput, vaults: &Vaults) -> Option<DeveloperLocation> {
        let path = base.path.join(self.path);
        if safe_directory(&path, vaults).is_err() {
            return None;
        }
        Some(DeveloperLocation {
            key: StorageKey {
                id: self.id.into(),
                path,
            },
            tool: self.tool.into(),
            label: self.label.into(),
            class: self.class,
            provenance: base.provenance.clone(),
            evidence: self.evidence.into(),
        })
    }
}

const fn section(
    id: &'static str,
    tool: &'static str,
    label: &'static str,
    class: StorageClass,
    path: &'static str,
    evidence: &'static str,
) -> Section {
    Section {
        id,
        tool,
        label,
        class,
        path,
        evidence,
    }
}

pub fn developer_locations() -> Vec<DeveloperLocation> {
    verified_developer_locations().unwrap_or_default()
}

pub fn verified_developer_locations() -> io::Result<Vec<DeveloperLocation>> {
    let vaults = Vaults::load()?;
    let locations = developer_locations_with(&vaults);
    vaults.confirm_current()?;
    Ok(locations)
}

pub(super) fn developer_locations_with(vaults: &Vaults) -> Vec<DeveloperLocation> {
    discover(&|key| env::var_os(key), env::home_dir(), vaults)
}

fn discover(
    read: &impl Fn(&str) -> Option<OsString>,
    home: Option<PathBuf>,
    vaults: &Vaults,
) -> Vec<DeveloperLocation> {
    use StorageClass::{Sdk, SharedCache, SharedDependencies, Toolchain};
    let home = home.filter(|path| path.is_absolute());
    let at_home = |path: &str| home.as_ref().map(|home| home.join(path));
    let env_dir = |key: &str| {
        read(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let local = env_dir("LOCALAPPDATA");
    let xdg_cache = env_dir("XDG_CACHE_HOME").or_else(|| at_home(".cache"));
    let xdg_data = env_dir("XDG_DATA_HOME").or_else(|| at_home(".local/share"));
    let cache = |sub: &str, windows_sub: &str| {
        if cfg!(windows) {
            local.as_ref().map(|path| path.join(windows_sub))
        } else if cfg!(target_os = "macos") {
            at_home("Library/Caches").map(|path| path.join(sub))
        } else {
            xdg_cache.as_ref().map(|path| path.join(sub))
        }
    };
    let npm_default = if cfg!(windows) {
        local.as_ref().map(|path| path.join("npm-cache"))
    } else {
        at_home(".npm")
    };
    let pnpm_default = if cfg!(windows) {
        local.as_ref().map(|path| path.join("pnpm/store"))
    } else if cfg!(target_os = "macos") {
        at_home("Library/pnpm/store")
    } else {
        xdg_data.as_ref().map(|path| path.join("pnpm/store"))
    };
    let pnpm_default = env_dir("PNPM_HOME")
        .map(|path| path.join("store"))
        .or(pnpm_default);
    let cargo = resolve(read, &["CARGO_HOME"], at_home(".cargo"));
    let choices = [
        (
            resolve(
                read,
                &["BUN_INSTALL_CACHE_DIR"],
                at_home(".bun/install/cache"),
            ),
            &[section(
                "bun-packages",
                "Bun",
                "Extracted package cache",
                SharedDependencies,
                "",
                "Versioned Bun package directories with regular package manifests",
            )][..],
        ),
        (
            resolve(read, &["npm_config_cache", "NPM_CONFIG_CACHE"], npm_default),
            &[section(
                "npm-content",
                "npm",
                "Content cache",
                SharedCache,
                "_cacache/content-v2",
                "npm content-addressable cache",
            )][..],
        ),
        (
            resolve(
                read,
                &["npm_config_store_dir", "NPM_CONFIG_STORE_DIR"],
                pnpm_default,
            ),
            &[
                section(
                    "pnpm-store-v11",
                    "pnpm",
                    "Package store v11",
                    SharedDependencies,
                    "v11/files",
                    "pnpm v11 content-addressable files",
                ),
                section(
                    "pnpm-store-v10",
                    "pnpm",
                    "Package store v10",
                    SharedDependencies,
                    "v10/files",
                    "pnpm v10 content-addressable files",
                ),
            ],
        ),
        (
            resolve(read, &["PIP_CACHE_DIR"], cache("pip", "pip/Cache")),
            &[
                section(
                    "pip-http",
                    "pip",
                    "HTTP cache",
                    SharedCache,
                    "http-v2",
                    "pip versioned HTTP response cache",
                ),
                section(
                    "pip-wheels",
                    "pip",
                    "Wheel cache",
                    SharedCache,
                    "wheels",
                    "pip wheel cache",
                ),
            ],
        ),
        (
            resolve(read, &["UV_CACHE_DIR"], cache("uv", "uv/cache")),
            &[section(
                "uv-archives",
                "uv",
                "Extracted packages",
                SharedDependencies,
                "archive-v0",
                "uv versioned extracted package archives",
            )],
        ),
        (
            cargo,
            &[
                section(
                    "cargo-downloads",
                    "Cargo",
                    "Registry downloads",
                    SharedCache,
                    "registry/cache",
                    "Cargo registry archive cache",
                ),
                section(
                    "cargo-sources",
                    "Cargo",
                    "Registry sources",
                    SharedDependencies,
                    "registry/src",
                    "Cargo registry source store",
                ),
            ],
        ),
        (
            resolve(read, &["RUSTUP_HOME"], at_home(".rustup")),
            &[section(
                "rustup-toolchains",
                "rustup",
                "Installed toolchains",
                Toolchain,
                "toolchains",
                "rustup installed toolchain directory",
            )],
        ),
        (
            resolve(read, &["GOCACHE"], cache("go-build", "go-build")),
            &[section(
                "go-build",
                "Go",
                "Compiler cache",
                SharedCache,
                "",
                "Go build cache README and cleanup marker",
            )],
        ),
        (
            resolve(read, &["ANDROID_HOME", "ANDROID_SDK_ROOT"], None),
            &[
                section(
                    "android-platforms",
                    "Android SDK",
                    "SDK platforms",
                    Sdk,
                    "platforms",
                    "Android SDK platform metadata and android.jar",
                ),
                section(
                    "android-build-tools",
                    "Android SDK",
                    "Build tools",
                    Toolchain,
                    "build-tools",
                    "Android SDK build-tool metadata and aapt2",
                ),
            ],
        ),
    ];
    let mut locations = Vec::new();
    for (base, sections) in choices {
        let Some(base) = base else {
            continue;
        };
        for section in sections {
            let Some(mut location) = section.locate(&base, vaults) else {
                continue;
            };
            if !has_evidence(&location, vaults) {
                continue;
            }
            if section.tool == "pnpm"
                && env_dir("PNPM_HOME").is_some()
                && location.provenance == "Platform default"
            {
                location.provenance = "PNPM_HOME".into();
            }
            locations.push(location);
        }
    }
    locations
}

fn bun_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 214
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

pub(super) fn bun_scope(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix('@'))
        .is_some_and(bun_name)
}

pub(super) fn bun_package(path: &Path) -> bool {
    let Some((package, generation)) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit_once("@@@"))
    else {
        return false;
    };
    let Some((name, version)) = package.rsplit_once('@') else {
        return false;
    };
    bun_name(name)
        && !generation.is_empty()
        && generation.bytes().all(|b| b.is_ascii_digit())
        && version.as_bytes().first().is_some_and(u8::is_ascii_digit)
        && version.contains('.')
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'))
        && fs::symlink_metadata(path.join("package.json"))
            .is_ok_and(|meta| meta.is_file() && !crate::policy::linked(&meta))
}

fn has_evidence(location: &DeveloperLocation, vaults: &Vaults) -> bool {
    let path = &location.key.path;
    let Ok(_root) = safe_directory(path, vaults) else {
        return false;
    };
    let regular = |path: &Path| {
        fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !crate::policy::linked(&meta))
    };
    let any_child = |predicate: &dyn Fn(&Path) -> bool| {
        fs::read_dir(path).is_ok_and(|entries| {
            entries.take(128).filter_map(Result::ok).any(|entry| {
                if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    return false;
                }
                let child = entry.path();
                let Ok(_guard) = safe_directory(&child, vaults) else {
                    return false;
                };
                predicate(&child)
            })
        })
    };
    match location.key.id.as_str() {
        "bun-packages" => any_child(&|child| {
            bun_package(child)
                || (bun_scope(child)
                    && fs::read_dir(child).is_ok_and(|entries| {
                        entries.take(128).filter_map(Result::ok).any(|entry| {
                            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                                return false;
                            }
                            let package = entry.path();
                            let Ok(_guard) = safe_directory(&package, vaults) else {
                                return false;
                            };
                            bun_package(&package)
                        })
                    }))
        }),
        "npm-content" => safe_directory(&path.join("sha512"), vaults).is_ok(),
        "go-build" => regular(&path.join("README")) && regular(&path.join("trim.txt")),
        "rustup-toolchains" => any_child(&|child| {
            let Ok(_bin) = safe_directory(&child.join("bin"), vaults) else {
                return false;
            };
            regular(&child.join(if cfg!(windows) {
                "bin/rustc.exe"
            } else {
                "bin/rustc"
            }))
        }),
        "android-platforms" => any_child(&|child| {
            regular(&child.join("source.properties")) && regular(&child.join("android.jar"))
        }),
        "android-build-tools" => any_child(&|child| {
            regular(&child.join("source.properties"))
                && regular(&child.join(if cfg!(windows) { "aapt2.exe" } else { "aapt2" }))
        }),
        _ => true,
    }
}

/// Inspect ancestors before probing a child. This catalog accepts only local
/// absolute folder paths and does not resolve links into another namespace.
pub(super) fn safe_directory(path: &Path, vaults: &Vaults) -> io::Result<Vec<fs::File>> {
    if !path.is_absolute()
        || path.parent().is_none()
        || path.to_str().is_none()
        || path
            .components()
            .any(|component| component == Component::ParentDir)
        || crate::policy::system_path(path)
        || crate::policy::has_git_marker(path)
    {
        return Err(io::Error::other("Directory is outside the storage catalog"));
    }
    #[cfg(windows)]
    {
        use std::{os::windows::ffi::OsStrExt, path::Prefix};
        use windows_sys::Win32::{
            Storage::FileSystem::GetDriveTypeW,
            System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
        };
        let drive = match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
                _ => return Err(io::Error::other("Storage location is not on a local drive")),
            },
            _ => return Err(io::Error::other("Storage location is not on a local drive")),
        };
        let root = PathBuf::from(format!("{}:\\", char::from(drive)));
        let name: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
        if !matches!(
            unsafe { GetDriveTypeW(name.as_ptr()) },
            DRIVE_FIXED | DRIVE_REMOVABLE
        ) {
            return Err(io::Error::other("Storage location is not on a local drive"));
        }
    }
    let ancestors: Vec<_> = path.ancestors().collect();
    let mut guards = Vec::new();
    for ancestor in ancestors.into_iter().rev() {
        let metadata = fs::symlink_metadata(ancestor)?;
        if !metadata.is_dir() || crate::policy::linked(&metadata) {
            return Err(io::Error::other(
                "Storage location contains a link or non-directory",
            ));
        }
        match vaults.directory(ancestor)? {
            Directory::Open(guard) => guards.extend(guard),
            Directory::Vault => {
                return Err(io::Error::other(
                    "Storage location is inside a StackRinse recovery vault",
                ))
            }
        }
    }
    Ok(guards)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_locations_use_only_known_subpaths() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        for directory in [
            "npm/_cacache/content-v2/sha512",
            "npm/_logs",
            "pnpm/v11/files",
            "uv/archive-v0",
            "sdk/platforms/android-36",
        ] {
            fs::create_dir_all(root.join(directory)).unwrap();
        }
        fs::write(
            root.join("sdk/platforms/android-36/source.properties"),
            b"synthetic",
        )
        .unwrap();
        fs::write(
            root.join("sdk/platforms/android-36/android.jar"),
            b"synthetic",
        )
        .unwrap();
        fs::write(root.join("npm/.npmrc"), b"synthetic placeholder").unwrap();
        let resolve_test = |key: &str| {
            let directory = match key {
                "npm_config_cache" => "npm",
                "npm_config_store_dir" => "pnpm",
                "UV_CACHE_DIR" => "uv",
                "ANDROID_HOME" => "sdk",
                _ => return None,
            };
            Some(root.join(directory).into_os_string())
        };
        let found = discover(&resolve_test, None, &Vaults::default());
        assert_eq!(
            found
                .iter()
                .map(|location| location.key.id.as_str())
                .collect::<Vec<_>>(),
            [
                "npm-content",
                "pnpm-store-v11",
                "uv-archives",
                "android-platforms"
            ]
        );
        assert_eq!(found[3].class, StorageClass::Sdk);
        assert_eq!(found[0].provenance, "npm_config_cache");
        assert!(found.iter().all(|location| location.key.path != root));
    }

    #[cfg(unix)]
    #[test]
    fn configured_intermediate_link_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("actual/_cacache/content-v2/sha512")).unwrap();
        std::os::unix::fs::symlink(root.join("actual"), root.join("link")).unwrap();
        let read =
            |key: &str| (key == "npm_config_cache").then(|| root.join("link").into_os_string());
        assert!(discover(&read, None, &Vaults::default()).is_empty());
    }
}
