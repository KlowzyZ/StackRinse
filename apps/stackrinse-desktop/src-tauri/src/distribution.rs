use crate::{
    history::{export, SCHEMA_VERSION},
    release_feed,
    settings::{Result, Settings, LOCATION_SCHEMA},
    store,
};
use serde::Serialize;
use std::{
    io::Write,
    path::Path,
    sync::{Mutex, TryLockError},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

const CACHE_TTL: Duration = Duration::from_secs(300);

#[derive(Default)]
pub struct ReleaseCache(Mutex<Option<CachedCheck>>);

struct CachedCheck {
    include_prerelease: bool,
    recorded: Instant,
    check: release_feed::Check,
}

#[tauri::command]
pub async fn check_for_updates(app: AppHandle) -> Result<release_feed::Check> {
    tauri::async_runtime::spawn_blocking(move || {
        let permitted = store(&app)
            .and_then(|store| store.read())
            .map_err(|_| "Could not read the update channel. Try reopening StackRinse.")?
            .include_prerelease_updates;
        let cache = app.state::<ReleaseCache>();
        let mut cached = cache.0.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => "A release check is already running.",
            TryLockError::Poisoned(_) => "The release check is unavailable. Restart StackRinse.",
        })?;
        if let Some(previous) = cached.as_ref().filter(|entry| {
            entry.include_prerelease == permitted && entry.recorded.elapsed() < CACHE_TTL
        }) {
            return Ok(previous.check.clone());
        }
        let check = release_feed::check(env!("CARGO_PKG_VERSION"), permitted)?;
        *cached = Some(CachedCheck {
            include_prerelease: permitted,
            recorded: Instant::now(),
            check: check.clone(),
        });
        Ok(check)
    })
    .await
    .map_err(|_| "The release check could not finish.".to_string())?
}

#[tauri::command]
pub fn set_update_channel(app: AppHandle, include_prerelease: bool) -> Result<Settings> {
    store(&app)
        .and_then(|store| {
            store.update(|settings| settings.include_prerelease_updates = include_prerelease)
        })
        .map_err(|_| "Could not save the update channel. Try again.".into())
}

#[tauri::command]
pub async fn open_release_page() -> Result<()> {
    tauri::async_runtime::spawn_blocking(open_site)
        .await
        .map_err(|_| "Could not open the official release page.".to_string())?
}

#[cfg(windows)]
fn open_site() -> Result<()> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

    let verb: Vec<_> = "open".encode_utf16().chain([0]).collect();
    let page: Vec<_> = release_feed::SITE.encode_utf16().chain([0]).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            page.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as isize <= 32 {
        return Err("Could not open the official release page.".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_site() -> Result<()> {
    #[cfg(target_os = "macos")]
    let opener = "/usr/bin/open";
    #[cfg(not(target_os = "macos"))]
    let opener = "/usr/bin/xdg-open";
    match std::process::Command::new(opener)
        .arg(release_feed::SITE)
        .status()
    {
        Ok(status) if status.success() => Ok(()),
        _ => Err("Could not open the official release page.".into()),
    }
}

#[derive(Serialize)]
struct DiagnosticReport {
    format_version: u32,
    application_version: &'static str,
    operating_system: &'static str,
    architecture: &'static str,
    webview_family: &'static str,
    location_settings_schema: u32,
    supported_history_schema: i64,
    drive_discovery: bool,
    local_docker_observation: bool,
    foreground_monitoring: bool,
    published_package_checks: bool,
    automatic_update_installation: bool,
}

fn diagnostic_report() -> DiagnosticReport {
    DiagnosticReport {
        format_version: 1,
        application_version: env!("CARGO_PKG_VERSION"),
        operating_system: std::env::consts::OS,
        architecture: std::env::consts::ARCH,
        webview_family: if cfg!(windows) {
            "WebView2"
        } else if cfg!(target_os = "macos") {
            "WKWebView"
        } else {
            "WebKitGTK"
        },
        location_settings_schema: LOCATION_SCHEMA,
        supported_history_schema: SCHEMA_VERSION,
        drive_discovery: cfg!(windows),
        local_docker_observation: cfg!(target_os = "linux"),
        foreground_monitoring: true,
        published_package_checks: matches!(
            release_feed::Target::current(),
            release_feed::Target::WindowsX64
        ),
        automatic_update_installation: false,
    }
}

#[tauri::command]
pub fn diagnostics_preview() -> Result<String> {
    serde_json::to_string_pretty(&diagnostic_report())
        .map(|mut report| {
            report.push('\n');
            report
        })
        .map_err(|_| "Could not prepare the diagnostic report.".into())
}

#[tauri::command]
pub async fn export_diagnostics(app: AppHandle) -> Result<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let report = diagnostics_preview()?;
        let Some(selected) = app
            .dialog()
            .file()
            .set_title("Save StackRinse diagnostics")
            .set_file_name("stackrinse-diagnostics.json")
            .add_filter("JSON report", &["json"])
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = selected
            .into_path()
            .map_err(|_| "The destination is unavailable.")?;
        save_diagnostics(&path, &report)?;
        Ok(true)
    })
    .await
    .map_err(|_| "Could not save the diagnostic report.".to_string())?
}

fn save_diagnostics(path: &Path, report: &str) -> Result<()> {
    export::publish(path, "json", |output| {
        output
            .write_all(report.as_bytes())
            .map_err(|_| "Could not write the diagnostic report.".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn diagnostics_are_an_allowlist_of_build_capabilities() {
        let report = diagnostics_preview().unwrap();
        let value: serde_json::Value = serde_json::from_str(&report).unwrap();
        let object = value.as_object().unwrap();
        assert_eq!(object.len(), 12);
        assert_eq!(value["format_version"], 1);
        assert_eq!(value["location_settings_schema"], LOCATION_SCHEMA);
        assert_eq!(value["supported_history_schema"], SCHEMA_VERSION);
        assert_eq!(value["automatic_update_installation"], false);
        assert!(report.len() < 1024);
        for private in [
            "path",
            "token",
            "username",
            "inventory",
            "environment",
            "repository",
        ] {
            assert!(!report.contains(private));
        }
    }

    #[test]
    fn diagnostics_save_the_preview_without_overwriting_existing_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("diagnostics.json");
        let report = diagnostics_preview().unwrap();
        save_diagnostics(&path, &report).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), report);
        assert!(save_diagnostics(&path, "different").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), report);
        assert!(save_diagnostics(&path.with_extension("txt"), &report).is_err());
    }
}
