//! The portable preview accepts only the two projects it creates in its profile.
use super::*;
use windows_sys::Win32::System::WindowsProgramming::DRIVE_FIXED;

const PROJECTS: &str = "Cleanup test folders";
const JOURNALS: &str = "Cleanup test vault";

impl Area {
    pub fn preview_paths(profile: &Path) -> Vec<PathBuf> {
        SLOTS
            .iter()
            .map(|slot| profile.join(PROJECTS).join(slot))
            .collect()
    }

    pub fn prepare_preview(
        profile: &Path,
        options: &ScanOptions,
        source: &[u8],
        bytecode: &[u8],
    ) -> Result<Self> {
        let parent = directory(
            profile
                .parent()
                .ok_or("The preview profile is unavailable.")?,
        )?;
        if missing(profile)? {
            fs::create_dir(profile)?;
        }
        let profile_pin = directory(profile)?;
        let volume = fixed_ntfs_root(profile)?;
        if identity(parent.leaf())?.0 != identity(profile_pin.leaf())?.0 {
            return Err("The preview profile crosses a volume boundary.".into());
        }
        let projects = profile.join(PROJECTS);
        let root = profile.join(JOURNALS);
        if missing(&root)? {
            // create_dir and create_new refuse any preexisting project or file. An interrupted
            // preparation leaves its data intact and cannot silently reenroll a replacement.
            fs::create_dir(&projects)?;
            let _projects = directory(&projects)?;
            for project in Self::preview_paths(profile) {
                fs::create_dir(&project)?;
                let _project = directory(&project)?;
                let cache = project.join(CACHE);
                fs::create_dir(&cache)?;
                let _cache = directory(&cache)?;
                write_fixture(
                    &project.join("pyproject.toml"),
                    b"[project]\nname = 'stackrinse-preview-sample'\nversion = '0.1.0'\n",
                )?;
                write_fixture(&project.join("preview_sample.py"), source)?;
                write_fixture(&cache.join("preview_sample.cpython-312.pyc"), bytecode)?;
            }
            provision(
                &root,
                &volume,
                true,
                &SLOTS,
                options,
                None,
                Some((&projects, source, bytecode)),
            )?;
        }
        Self::reopen_area(volume, &root, true, &SLOTS, options, true, Some(&projects))
    }

    pub fn open_preview(profile: &Path, options: &ScanOptions) -> Result<Option<Self>> {
        let root = profile.join(JOURNALS);
        if missing(&root)? {
            return Ok(None);
        }
        let volume = fixed_ntfs_root(profile)?;
        Self::reopen_area(
            volume,
            &root,
            true,
            &SLOTS,
            options,
            true,
            Some(&profile.join(PROJECTS)),
        )
        .map(Some)
    }

    pub fn preview_index(profile: &Path, project: &Path) -> Result<usize> {
        for (index, expected) in Self::preview_paths(profile).iter().enumerate() {
            if project == expected {
                return Ok(index);
            }
            if let Ok(_pins) = directory(expected) {
                if expected.canonicalize()? == project {
                    return Ok(index);
                }
            }
        }
        Err("Choose one of the disposable folders created by this preview.".into())
    }

    pub fn preview_evidence(
        profile: &Path,
        picked: &Path,
        options: &ScanOptions,
    ) -> Result<ShellEvidence> {
        let index = Self::preview_index(profile, picked)?;
        Self::project_evidence(&Self::preview_paths(profile)[index], picked, options)
    }
}

fn write_fixture(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn fixed_ntfs_root(profile: &Path) -> Result<PathBuf> {
    let _pins = directory(profile)?;
    let root = profile
        .ancestors()
        .last()
        .ok_or("The preview profile has no volume root.")?;
    let wide: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the verified drive root is NUL-terminated.
    if unsafe { GetDriveTypeW(wide.as_ptr()) } != DRIVE_FIXED {
        return Err("The experimental preview requires a local fixed NTFS volume.".into());
    }
    Ok(root.to_owned())
}
