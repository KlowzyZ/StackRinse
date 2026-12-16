//! Trash on macOS and Linux through the `trash` crate.

use std::path::Path;

#[cfg(target_os = "macos")]
pub(crate) fn recycle(path: &Path) -> Result<(), String> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};
    let mut context = trash::TrashContext::default();
    // NSFileManager trashItemAtURL: no Finder automation prompt, and it fails
    // instead of deleting when a volume has no Trash.
    context.set_delete_method(DeleteMethod::NsFileManager);
    context
        .delete(path)
        .map_err(|error| format!("Could not move to the Trash: {error}"))
}

/// The freedesktop Trash this item would land in must be on the same
/// filesystem. Otherwise the `trash` crate copies the whole tree across
/// devices, which is slow and surprising for a cleanup tool, so we refuse.
#[cfg(not(target_os = "macos"))]
pub(crate) fn recycle(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let item =
        std::fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| Path::new(dir).is_absolute())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))
        .ok_or("No home Trash folder is available.")?;
    let trash_dir = data.join("Trash");
    // The Trash folder may not exist yet; its nearest existing ancestor decides the device.
    let device = trash_dir
        .ancestors()
        .find_map(|dir| std::fs::metadata(dir).ok())
        .map(|meta| meta.dev())
        .ok_or("No home Trash folder is available.")?;
    if device != item.dev() {
        return Err(
            "The Trash is on a different drive from this folder. Nothing was moved; use permanent deletion for this drive."
                .into(),
        );
    }
    trash::delete(path).map_err(|error| format!("Could not move to the Trash: {error}"))
}
