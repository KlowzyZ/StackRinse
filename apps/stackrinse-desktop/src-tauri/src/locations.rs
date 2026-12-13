use crate::{
    get_settings, lock,
    settings::{RecentScan, Result, Settings, Workspace},
    store, Session,
};
use serde::{Deserialize, Serialize};
use stackrinse_core::{
    folder_root,
    volumes::{self, VolumeInventory},
    ScopeKind,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FolderStatus {
    path: PathBuf,
    canonical: Option<PathBuf>,
    problem: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum WorkspaceEdit {
    Save {
        id: Option<u64>,
        name: String,
        folders: Vec<PathBuf>,
    },
    Remove {
        id: u64,
    },
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ScanRequest {
    pub roots: Vec<PathBuf>,
    pub kind: ScopeKind,
    pub remember: Option<bool>,
}

impl ScanRequest {
    pub(super) fn resolve(self, settings: &Settings, session: &Session) -> Result<RecentScan> {
        let mut roots = self.roots;
        let mut kind = self.kind;
        let label = match &mut kind {
            ScopeKind::Folders => "Folders".into(),
            ScopeKind::Project => {
                if roots.len() != 1
                    || !lock(&session.last_scan)?
                        .as_ref()
                        .is_some_and(|scan| scan.report.projects.iter().any(|p| p.path == roots[0]))
                {
                    return Err("Select a project from the current inventory.".into());
                }
                "Project".into()
            }
            ScopeKind::Workspaces { ids } => {
                if !roots.is_empty() || ids.is_empty() || ids.len() > 64 {
                    return Err("Select saved workspaces to scan.".into());
                }
                ids.sort_unstable();
                ids.dedup();
                let mut names = Vec::new();
                let mut seen = HashSet::new();
                for id in ids {
                    let workspace = settings
                        .workspaces
                        .iter()
                        .find(|w| &w.id == id)
                        .ok_or("A selected workspace was removed.")?;
                    names.push(workspace.name.as_str());
                    for folder in &workspace.folders {
                        if seen.insert(folder) {
                            roots.push(folder.clone());
                        }
                    }
                }
                if names.len() == 1 {
                    names[0].to_owned()
                } else {
                    format!("{} workspaces", names.len())
                }
            }
            ScopeKind::Drives { volumes } | ScopeKind::AllDrives { volumes } => {
                if !roots.is_empty() || volumes.is_empty() || volumes.len() > 26 {
                    return Err("Select available drives to scan.".into());
                }
                volumes.sort();
                volumes.dedup_by(|a, b| a.id == b.id);
                if matches!(kind, ScopeKind::AllDrives { .. }) {
                    "All drives".into()
                } else {
                    "Drives".into()
                }
            }
        };
        if roots.len() > 256 {
            return Err("Select up to 256 folders per scan.".into());
        }
        Ok(RecentScan { label, roots, kind })
    }
}

#[tauri::command]
pub(crate) async fn list_volumes() -> Result<VolumeInventory> {
    tauri::async_runtime::spawn_blocking(|| volumes::volumes().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn pick_folders(app: AppHandle) -> Result<Vec<PathBuf>> {
    let picker = app.clone();
    let result: Vec<PathBuf> = tauri::async_runtime::spawn_blocking(move || {
        picker
            .dialog()
            .file()
            .set_title("Choose StackRinse scan folders")
            .blocking_pick_folders()
            .unwrap_or_default()
            .into_iter()
            .map(|path| path.into_path().map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>>>()
    })
    .await
    .map_err(|e| e.to_string())??;
    #[cfg(all(windows, feature = "managed-shell-qualification"))]
    crate::managed::record_picker(&app, &result)?;
    Ok(result)
}

#[tauri::command]
pub(crate) async fn inspect_folders(paths: Vec<PathBuf>) -> Result<Vec<FolderStatus>> {
    if paths.len() > 256 {
        return Err("Select up to 256 folders.".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let mut result: Vec<_> = paths
            .into_iter()
            .map(|path| match folder_root(&path) {
                Ok(canonical) => FolderStatus {
                    path,
                    canonical: Some(canonical),
                    problem: None,
                },
                Err(error) => FolderStatus {
                    path,
                    canonical: None,
                    problem: Some(error.to_string()),
                },
            })
            .collect();
        let mut accepted: Vec<usize> = Vec::new();
        let mut ordered: Vec<_> = (0..result.len()).collect();
        ordered.sort_by_key(|&i| {
            result[i]
                .canonical
                .as_ref()
                .map_or(0, |p| p.components().count())
        });
        for i in ordered {
            let Some(path) = result[i].canonical.as_ref() else {
                continue;
            };
            if let Some(&ancestor) = accepted.iter().find(|&&j| {
                stackrinse_core::within(path, result[j].canonical.as_ref().expect("valid folder"))
            }) {
                result[i].problem = Some(format!("Covered by {}", result[ancestor].path.display()));
            } else {
                accepted.push(i);
            }
        }
        result
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn edit_workspace(app: AppHandle, edit: WorkspaceEdit) -> Result<Settings> {
    let mut problem = None;
    let settings = store(&app)?.update(|settings| match edit {
        WorkspaceEdit::Save {
            id: Some(id),
            name,
            folders,
        } => {
            if let Some(workspace) = settings.workspaces.iter_mut().find(|w| w.id == id) {
                workspace.name = name.trim().into();
                workspace.folders = folders;
            } else {
                problem = Some("This workspace was removed.");
            }
        }
        WorkspaceEdit::Save {
            id: None,
            name,
            folders,
        } => {
            let id = settings.next_workspace_id;
            settings.next_workspace_id = id.saturating_add(1);
            settings.workspaces.push(Workspace {
                id,
                name: name.trim().into(),
                folders,
            });
        }
        WorkspaceEdit::Remove { id } => {
            settings.workspaces.retain(|workspace| workspace.id != id);
        }
    })?;
    problem.map_or(Ok(settings), |error| Err(error.into()))
}

#[tauri::command]
pub(crate) async fn open_folder(
    path: PathBuf,
    volume: Option<volumes::VolumeSelection>,
) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(volume) = volume {
            volumes::drive_root(&volume, false).map_err(|error| error.to_string())?;
            if !stackrinse_core::within(&path, &volume.root) {
                return Err("The folder is outside the selected drive.".into());
            }
        }
        let canonical = folder_root(&path).map_err(|error| error.to_string())?;
        #[cfg(windows)]
        let canonical = {
            // Explorer handles DOS paths without the verbatim prefix. Keep that
            // prefix for long paths and names that require literal spelling.
            let display = canonical.to_string_lossy();
            if display.len() < 260
                && display.get(5..6) == Some(":")
                && !display.split('\\').any(|part| part.ends_with(['.', ' ']))
            {
                PathBuf::from(display.strip_prefix(r"\\?\").unwrap_or(&display))
            } else {
                canonical
            }
        };
        reveal(&canonical)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(windows)]
fn reveal(path: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let verb: Vec<_> = "explore".encode_utf16().chain([0]).collect();
    let status = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if status as isize <= 32 {
        return Err("The file manager could not open this folder.".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn reveal(path: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut open = std::process::Command::new("/usr/bin/open");
        open.args(["-a", "Finder"]);
        open
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = std::process::Command::new("/usr/bin/xdg-open");
    match command.arg(path).status() {
        Ok(status) if status.success() => Ok(()),
        _ => Err("The file manager could not open this folder.".into()),
    }
}

#[tauri::command]
pub(crate) fn exclude_location(
    app: AppHandle,
    session: State<'_, Session>,
    path: PathBuf,
) -> Result<Settings> {
    if !lock(&session.last_scan)?.as_ref().is_some_and(|scan| {
        scan.report
            .projects
            .iter()
            .any(|p| p.path == path || p.candidates.iter().any(|c| c.path == path))
    }) {
        return Err("Select a location from the current inventory.".into());
    }
    let result = store(&app)?.update(|settings| {
        if !settings.excluded_paths.contains(&path) {
            settings.excluded_paths.push(path);
        }
    })?;
    *lock(&session.last_scan)? = None;
    Ok(result)
}

#[tauri::command]
pub(crate) fn remove_location_exclusion(app: AppHandle, path: PathBuf) -> Result<Settings> {
    store(&app)?.update(|settings| settings.excluded_paths.retain(|p| p != &path))
}

pub(super) fn settings_and_scope(
    app: &AppHandle,
    request: Option<ScanRequest>,
    session: &Session,
) -> Result<(Settings, RecentScan)> {
    let settings = get_settings(app.clone())?;
    let scope = match request {
        Some(request) => request.resolve(&settings, session)?,
        None => RecentScan {
            label: "Folders".into(),
            roots: settings.roots.clone(),
            kind: ScopeKind::Folders,
        },
    };
    Ok((settings, scope))
}
