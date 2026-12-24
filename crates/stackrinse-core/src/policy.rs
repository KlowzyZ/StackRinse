use crate::ScanOptions;
use std::{
    fs::{self, Metadata},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Folder name used by the retired recovery-vault preview. Matched by name only.
pub const VAULT_DIRECTORY: &str = ".stackrinse-quarantine";

pub fn reserved_vault(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(VAULT_DIRECTORY))
}

pub const VAULT_LEAF: &str = "artifact.stackrinse-held";

pub fn held_vault_file(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(VAULT_LEAF))
}

/// How an entry inside an artifact relates to filesystem links.
pub enum LinkKind {
    /// A regular file or directory.
    None,
    /// A symbolic link or junction. Cleanup removes the link and never its target.
    Link,
    /// Any other reparse point, such as a cloud-files placeholder.
    #[cfg_attr(not(windows), allow(dead_code))]
    Other,
}

pub fn link_kind(meta: &Metadata) -> LinkKind {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        let attributes = meta.file_attributes();
        // Offline, recall-on-open and recall-on-data-access placeholders.
        if attributes & (0x1000 | 0x40000 | 0x400000) != 0 {
            return LinkKind::Other;
        }
        if attributes & 0x400 != 0 {
            return LinkKind::Link;
        }
    }
    if meta.file_type().is_symlink() {
        LinkKind::Link
    } else {
        LinkKind::None
    }
}

/// Resolve `.` and `..` without touching the filesystem, so a link target
/// can be compared with a directory without following anything.
pub fn lexical(path: &Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

pub fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

#[cfg(unix)]
pub fn other_volume(root: &Metadata, child: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    root.dev() != child.dev()
}

#[cfg(windows)]
pub fn other_volume(_: &Metadata, _: &Metadata) -> bool {
    false
}

pub fn system_path(path: &Path) -> bool {
    #[cfg(unix)]
    {
        [
            "/bin",
            "/boot",
            "/dev",
            "/etc",
            "/lib",
            "/lib64",
            "/proc",
            "/root",
            "/run",
            "/sbin",
            "/sys",
            "/usr",
            "/var/lib",
            "/var/log",
            "/System",
            "/Library",
            "/Applications",
            "/private/etc",
            "/private/var/db",
        ]
        .iter()
        .any(|p| path.starts_with(p))
    }
    #[cfg(windows)]
    {
        // Canonical paths can use a verbatim drive prefix. Compare components.
        let first = path.components().find_map(|c| match c {
            std::path::Component::Normal(v) => Some(v.to_string_lossy().to_ascii_lowercase()),
            _ => None,
        });
        use std::sync::OnceLock;
        static SYSTEM_DIRECTORY: OnceLock<Option<String>> = OnceLock::new();
        let system = SYSTEM_DIRECTORY.get_or_init(|| {
            let mut path = [0u16; 32768];
            let size = unsafe {
                windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW(
                    path.as_mut_ptr(),
                    path.len() as u32,
                )
            } as usize;
            (size > 0 && size < path.len()).then(|| {
                let system = String::from_utf16_lossy(&path[..size]);
                system
                    .rsplit('\\')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
            })
        });
        (first.is_some() && first.as_ref() == system.as_ref())
            || first.is_some_and(|name| system_entry(&name))
    }
}

#[cfg(windows)]
fn same_basename(name: &std::ffi::OsStr, excluded: &std::ffi::OsStr) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};

    if name.as_encoded_bytes().is_ascii() && excluded.as_encoded_bytes().is_ascii() {
        return name.eq_ignore_ascii_case(excluded);
    }
    let name: Vec<_> = name.encode_wide().collect();
    let excluded: Vec<_> = excluded.encode_wide().collect();
    // SAFETY: both slices remain live and the explicit lengths count UTF-16 units.
    unsafe {
        CompareStringOrdinal(
            name.as_ptr(),
            name.len() as i32,
            excluded.as_ptr(),
            excluded.len() as i32,
            1,
        ) == CSTR_EQUAL
    }
}

#[cfg(not(windows))]
fn same_basename(name: &std::ffi::OsStr, excluded: &std::ffi::OsStr) -> bool {
    name == excluded
}

pub fn within(path: &Path, ancestor: &Path) -> bool {
    #[cfg(not(windows))]
    return path.starts_with(ancestor);
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut child = path.components();
        ancestor.components().all(|part| {
            child.next().is_some_and(|next| {
                // read_link can return C:\... while canonicalize uses \\?\C:\...
                if let (Component::Prefix(a), Component::Prefix(b)) = (next, part) {
                    if let (
                        Prefix::Disk(x) | Prefix::VerbatimDisk(x),
                        Prefix::Disk(y) | Prefix::VerbatimDisk(y),
                    ) = (a.kind(), b.kind())
                    {
                        return x == y;
                    }
                }
                same_basename(next.as_os_str(), part.as_os_str())
            })
        })
    }
}

fn system_entry(name: &str) -> bool {
    matches!(
        name,
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "system volume information"
            | "$recycle.bin"
            | "recycler"
            | "recovery"
            | "boot"
            | "windows.old"
            | "$windows.~bt"
            | "$windows.~ws"
            | "efi"
            | "perflogs"
            | "documents and settings"
    )
}

pub fn drive_discovery_skip(path: &Path, root: &Path) -> bool {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative.components().next().is_some_and(|entry| {
        system_entry(&entry.as_os_str().to_string_lossy().to_ascii_lowercase())
    }) || path.file_name().is_some_and(|name| {
        [
            "AppData",
            "Local Settings",
            ".npm",
            ".pnpm-store",
            ".nuget",
            ".rustup",
            ".cache",
            ".pub-cache",
            ".m2",
            ".vscode",
            ".gradle",
            ".cargo",
            "site-packages",
        ]
        .iter()
        .any(|skip| name.eq_ignore_ascii_case(skip))
    })
}

pub fn excluded(path: &Path, opts: &ScanOptions) -> bool {
    opts.exclusions.iter().any(|e| {
        if e.is_absolute() {
            within(path, e)
        } else {
            // Traversal checks every visited directory. Keep case folding on
            // the current entry so an outside ancestor (such as AppData/Local)
            // cannot silently exclude the selected workspace.
            path.file_name()
                .is_some_and(|name| same_basename(name, e.as_os_str()))
        }
    })
}

pub fn has_git_marker(path: &Path) -> bool {
    path.components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
}

pub fn repository_boundary(path: &Path) -> Option<&'static str> {
    let mut seen = false;
    for dir in path.ancestors() {
        match fs::symlink_metadata(dir.join(".git")) {
            Ok(m) if linked(&m) || !m.is_dir() => {
                return Some("Linked Git worktree or submodule boundary.")
            }
            Ok(_) if seen => return Some("Nested Git repository boundary."),
            Ok(_) => seen = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Some("Repository boundary could not be inspected."),
        }
    }
    None
}

pub fn tracked(project: &Path, relative: &str, cancel: &AtomicBool) -> Option<&'static str> {
    if cancel.load(Ordering::Relaxed) {
        return Some("The Git index could not be verified.");
    }
    let mut repository = None;
    for dir in project.ancestors() {
        match fs::symlink_metadata(dir.join(".git")) {
            Ok(_) => {
                repository = Some(dir);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Some("Repository boundary could not be inspected."),
        }
    }
    let repository = repository?;
    let artifact = project
        .strip_prefix(repository)
        .expect("repository is an ancestor")
        .join(relative);
    let Some(artifact) = artifact.to_str() else {
        return Some("The Git index could not be verified.");
    };
    #[cfg(windows)]
    let artifact = &artifact.replace('\\', "/");
    match crate::git_index::tracked(&repository.join(".git"), artifact) {
        Ok(crate::git_index::Tracked::Yes) => {
            Some("The Git index contains tracked paths in this artifact.")
        }
        Ok(crate::git_index::Tracked::No) => None,
        Err(_) => Some("The Git index could not be verified."),
    }
}
