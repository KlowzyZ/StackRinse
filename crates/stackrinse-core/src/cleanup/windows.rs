//! Use only the Shell's recycle operation. A delete operation with a
//! "recycle if possible" flag is not a guarantee against permanent deletion.
use std::{os::windows::ffi::OsStrExt, path::Path};
use windows::{
    core::{Result, HSTRING, PCWSTR},
    Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW},
        System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::Shell::{
            BHID_Transfer, FOLDERID_RecycleBinFolder, IShellItem, ITransferSource,
            SHCreateItemFromParsingName, SHGetKnownFolderItem, SHQueryRecycleBinW, KF_FLAG_DEFAULT,
            SHQUERYRBINFO, TSF_NORMAL,
        },
    },
};

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Is there a local Recycle Bin for the drive that holds `path`?
fn recycle_bin_available(path: &str) -> std::result::Result<(), String> {
    let mut root = [0u16; 1024];
    unsafe { GetVolumePathNameW(PCWSTR(wide(path).as_ptr()), &mut root) }
        .map_err(|error| format!("Could not find the drive for this folder: {error}"))?;
    let root = PCWSTR(root.as_ptr());
    if unsafe { GetDriveTypeW(root) } != 3 {
        return Err("Recycling requires a local fixed drive.".into());
    }
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(root, &mut info) }
        .map_err(|_| "This drive has no Recycle Bin.".to_string())
}

fn recycle_item(path: &str, expected: super::Id) -> Result<()> {
    // RecycleItem returns the destination shell item. Never retry with DeleteItem.
    unsafe {
        let source: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let transfer: ITransferSource = source.GetParent()?.BindToHandler(None, &BHID_Transfer)?;
        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        if super::id(Path::new(path)).ok() != Some(expected) {
            return Err(windows::Win32::Foundation::E_ABORT.into());
        }
        transfer.RecycleItem(&source, &bin, TSF_NORMAL.0 as u32)?;
        Ok(())
    }
}

pub(crate) fn recycle(path: &Path, expected: super::Id) -> std::result::Result<(), String> {
    let canonical = path.canonicalize().map_err(|e| e.to_string())?;
    let text = canonical.to_str().ok_or("Invalid path")?;
    let shell = text.strip_prefix(r"\\?\").unwrap_or(text);
    if !matches!(
        shell.as_bytes(),
        [b'a'..=b'z' | b'A'..=b'Z', b':', b'\\', ..]
    ) || shell.split('\\').any(|part| part.ends_with(['.', ' ']))
        || super::id(Path::new(shell)).ok() != Some(expected)
    {
        return Err("Cannot resolve a local Recycle Bin path.".into());
    }
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                    .ok()
                    .map_err(|e| e.to_string())?;
                let result = recycle_bin_available(shell).and_then(|()| {
                    recycle_item(shell, expected)
                        .map_err(|e| format!("Could not recycle this folder: {e}"))
                });
                unsafe { CoUninitialize() };
                result?;
                match path.symlink_metadata() {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    _ => Err("Windows did not confirm the move.".into()),
                }
            })
            .join()
            .unwrap_or_else(|_| Err("The Recycle Bin operation failed unexpectedly.".into()))
    })
}
