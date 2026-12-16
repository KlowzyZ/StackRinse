//! Recycle Bin cleanup through IFileOperation.
//!
//! The shell deletes an item permanently when the Recycle Bin can't take it
//! (no bin on the drive, item too large for the bin, network drive). With
//! FOF_NO_UI it would do that silently. A progress sink sees each item just
//! before deletion and aborts unless the shell says it will recycle it.

use std::{
    os::windows::ffi::OsStrExt,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::{
    core::{implement, Ref, Result, HRESULT, HSTRING, PCWSTR},
    Win32::{
        Foundation::E_ABORT,
        Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
            COINIT_DISABLE_OLE1DDE,
        },
        UI::Shell::{
            FileOperation, IFileOperation, IFileOperationProgressSink,
            IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName,
            SHQueryRecycleBinW, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOF_ALLOWUNDO, FOF_NO_UI,
            SHQUERYRBINFO, TSF_DELETE_RECYCLE_IF_POSSIBLE,
        },
    },
};

const DRIVE_REMOTE: u32 = 4;

/// Shell APIs don't take `\\?\` paths. Convert verbatim drive and UNC forms.
fn shell_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        text.into_owned()
    }
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[implement(IFileOperationProgressSink)]
struct RecycleOnly {
    refused: Arc<AtomicBool>,
}

#[allow(non_snake_case)]
impl IFileOperationProgressSink_Impl for RecycleOnly_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.refused.store(true, Ordering::SeqCst);
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// Is there a local Recycle Bin for the drive that holds `path`?
fn recycle_bin_available(path: &str) -> std::result::Result<(), String> {
    let mut root = [0u16; 1024];
    unsafe { GetVolumePathNameW(PCWSTR(wide(path).as_ptr()), &mut root) }
        .map_err(|error| format!("Could not find the drive for this folder: {error}"))?;
    let root = PCWSTR(root.as_ptr());
    if unsafe { GetDriveTypeW(root) } == DRIVE_REMOTE {
        return Err("Network drives have no Recycle Bin.".into());
    }
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    unsafe { SHQueryRecycleBinW(root, &mut info) }
        .map_err(|_| "This drive has no Recycle Bin.".to_string())
}

fn recycle_on_this_thread(path: &str) -> std::result::Result<(), String> {
    recycle_bin_available(path)?;
    let operation: IFileOperation =
        unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
            .map_err(|error| format!("The Recycle Bin is unavailable: {error}"))?;
    let refused = Arc::new(AtomicBool::new(false));
    let sink: IFileOperationProgressSink = RecycleOnly {
        refused: refused.clone(),
    }
    .into();
    let run = || -> Result<bool> {
        unsafe {
            operation.SetOperationFlags(
                FOF_NO_UI | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE,
            )?;
            let cookie = operation.Advise(&sink)?;
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
            operation.DeleteItem(&item, None)?;
            let performed = operation.PerformOperations();
            let aborted = operation.GetAnyOperationsAborted()?.as_bool();
            let _ = operation.Unadvise(cookie);
            performed.map(|()| aborted)
        }
    };
    let result = run();
    if refused.load(Ordering::SeqCst) {
        return Err(
            "The Recycle Bin can't take this folder (it may be too large), so nothing was deleted."
                .into(),
        );
    }
    match result {
        Ok(false) => Ok(()),
        Ok(true) => Err("The move to the Recycle Bin was cancelled.".into()),
        Err(error) => Err(format!("Could not move to the Recycle Bin: {error}")),
    }
}

/// Move one folder to the Recycle Bin, or refuse. Never deletes permanently.
pub(crate) fn recycle(path: &Path) -> std::result::Result<(), String> {
    let path = shell_path(path);
    // Run on a fresh single-threaded apartment so callers' COM state doesn't matter.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                let init = unsafe {
                    CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                };
                let result = recycle_on_this_thread(&path);
                if init.is_ok() {
                    unsafe { CoUninitialize() };
                }
                result
            })
            .join()
            .unwrap_or_else(|_| Err("The Recycle Bin operation failed unexpectedly.".into()))
    })
}
