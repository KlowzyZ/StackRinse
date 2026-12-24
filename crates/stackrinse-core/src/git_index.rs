//! Tracked-file protection that reads the Git index directly.
//!
//! StackRinse never runs `git`. The index is read with `gix-index`, so the
//! check works on machines without Git on PATH and runs no hooks, filters,
//! fsmonitor or configuration from the repository.

use bstr::{BStr, ByteSlice};
use std::{fs, io, path::Path};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Tracked {
    No,
    Yes,
}

fn object_hash(git_dir: &Path) -> gix_index::hash::Kind {
    let config = fs::read(git_dir.join("config")).unwrap_or_default();
    let config = config.to_ascii_lowercase();
    let sha256 = config.lines().any(|line| {
        let line = line.trim();
        line.starts_with(b"objectformat") && line.contains_str("sha256")
    });
    if sha256 {
        gix_index::hash::Kind::Sha256
    } else {
        gix_index::hash::Kind::Sha1
    }
}

fn load(git_dir: &Path) -> io::Result<Option<gix_index::File>> {
    let path = git_dir.join("index");
    match fs::symlink_metadata(git_dir.join("index.lock")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        _ => return Err(io::Error::other("Git index is being updated")),
    }
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && !crate::policy::linked(&meta) => {}
        Ok(_) => return Err(io::Error::other("Unexpected Git index type")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    // A same-size index replacement can preserve mtime. Never authorize from a cache.
    let file = gix_index::File::at(&path, object_hash(git_dir), false, Default::default())
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(Some(file))
}

fn equal(a: &[u8], b: &[u8]) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// True when `path` is `dir` or lies inside it.
fn inside(path: &[u8], dir: &[u8]) -> bool {
    path.len() >= dir.len()
        && equal(&path[..dir.len()], dir)
        && (path.len() == dir.len() || path[dir.len()] == b'/')
}

/// Does the index of the repository at `git_dir` track `artifact` or
/// anything inside it? `artifact` is repository-relative and slash-separated.
pub(crate) fn tracked(git_dir: &Path, artifact: &str) -> io::Result<Tracked> {
    let Some(index) = load(git_dir)? else {
        return Ok(Tracked::No);
    };
    let artifact = artifact.trim_end_matches('/').as_bytes();
    let hit = |entry: &gix_index::Entry| {
        let path: &BStr = entry.path(&index);
        let path = path.trim_end_with(|c| c == '/');
        // A sparse directory entry that contains the artifact also counts.
        inside(path, artifact)
            || (entry.mode == gix_index::entry::Mode::DIR && inside(artifact, path))
    };
    let found = if cfg!(any(windows, target_os = "macos")) || index.is_sparse() {
        index.entries().iter().any(hit)
    } else {
        let mut prefix = artifact.to_vec();
        prefix.push(b'/');
        index.entry_by_path(artifact.as_bstr()).is_some()
            || index
                .prefixed_entries_range(prefix.as_bstr())
                .is_some_and(|range| !range.is_empty())
    };
    Ok(if found { Tracked::Yes } else { Tracked::No })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn reads_tracked_paths_without_running_git() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path();
        let git = |args: &[&str]| {
            assert!(Command::new("git")
                .arg("-C")
                .arg(repo)
                .args(args)
                .env(
                    "GIT_CONFIG_GLOBAL",
                    if cfg!(windows) { "NUL" } else { "/dev/null" },
                )
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .unwrap()
                .success())
        };
        let git_dir = repo.join(".git");
        git(&["init", "-q"]);
        // No index yet: nothing is tracked.
        assert_eq!(tracked(&git_dir, "app/dist").unwrap(), Tracked::No);
        fs::create_dir_all(repo.join("app/dist")).unwrap();
        fs::write(repo.join("app/dist/keep.js"), "x").unwrap();
        fs::write(repo.join("app/dist2"), "x").unwrap();
        git(&["add", "app"]);
        assert_eq!(tracked(&git_dir, "app/dist").unwrap(), Tracked::Yes);
        assert_eq!(tracked(&git_dir, "app/dist/").unwrap(), Tracked::Yes);
        assert_eq!(tracked(&git_dir, "app/build").unwrap(), Tracked::No);
        // A sibling that only shares a name prefix is not inside the artifact.
        assert_eq!(tracked(&git_dir, "app/dis").unwrap(), Tracked::No);
        // Replacing an index with one of the same length and mtime must
        // never reuse the earlier "not tracked" answer.
        let index = git_dir.join("index");
        let stamp = fs::metadata(&index).unwrap().modified().unwrap();
        git(&["mv", "app/dist2", "app/build"]);
        fs::OpenOptions::new()
            .write(true)
            .open(&index)
            .unwrap()
            .set_modified(stamp)
            .unwrap();
        assert_eq!(tracked(&git_dir, "app/build").unwrap(), Tracked::Yes);
        // A damaged index never approves cleanup.
        fs::write(git_dir.join("index"), b"DIRC broken").unwrap();
        assert!(tracked(&git_dir, "app/build").is_err());
    }
}
