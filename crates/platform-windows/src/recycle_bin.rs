//! Deleting to the Recycle Bin.

use std::path::Path;
use std::thread;

use flashback_ports::trash::{Trash, TrashError};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FOFX_EARLYFAILURE,
    FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName,
};
use windows::core::HSTRING;

/// The Recycle Bin of the current user.
#[derive(Debug, Default)]
pub struct RecycleBin;

impl Trash for RecycleBin {
    fn discard(&self, folder: &Path) -> Result<(), TrashError> {
        // The shell needs a thread set up in its own way, so it gets a new one.
        thread::scope(|scope| scope.spawn(|| recycle(folder)).join())
            .unwrap_or_else(|_| Err(TrashError::Failed("unexpected error".to_owned())))
    }
}

/// Must run on a thread that does not use COM yet.
#[allow(unsafe_code)]
fn recycle(folder: &Path) -> Result<(), TrashError> {
    // SAFETY: COM is started first and stopped last on this thread, and every
    // COM object is gone before that, because `delete` owns them.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            .ok()
            .map_err(failed)?;
        let result = delete(folder);
        CoUninitialize();
        result
    }
}

/// # Safety
///
/// COM must be running on this thread.
#[allow(unsafe_code)]
unsafe fn delete(folder: &Path) -> Result<(), TrashError> {
    // SAFETY: the caller started COM, and all arguments outlive the calls.
    unsafe {
        let operation: IFileOperation =
            CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(failed)?;
        // Windows still asks if something would be deleted for good, for
        // example on a drive without a Recycle Bin.
        operation
            .SetOperationFlags(
                FOFX_RECYCLEONDELETE
                    | FOFX_EARLYFAILURE
                    | FOF_NOCONFIRMATION
                    | FOF_WANTNUKEWARNING
                    | FOF_NOERRORUI
                    | FOF_SILENT,
            )
            .map_err(failed)?;
        let item: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(folder), None).map_err(failed)?;
        operation.DeleteItem(&item, None).map_err(failed)?;
        operation.PerformOperations().map_err(failed)?;
        if operation
            .GetAnyOperationsAborted()
            .map_err(failed)?
            .as_bool()
        {
            return Err(TrashError::Cancelled);
        }
    }
    Ok(())
}

fn failed(error: windows::core::Error) -> TrashError {
    TrashError::Failed(error.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_is_an_error() {
        let folder = std::env::temp_dir().join("flashback-does-not-exist");
        assert!(matches!(
            RecycleBin.discard(&folder),
            Err(TrashError::Failed(_))
        ));
    }

    #[test]
    #[ignore = "leaves a small folder in the Recycle Bin"]
    fn a_folder_goes_to_the_bin() {
        let folder = std::env::temp_dir().join("flashback-recycle-test");
        std::fs::create_dir_all(folder.join("raw")).unwrap();
        std::fs::write(folder.join("raw").join("photo.txt"), "test").unwrap();
        RecycleBin.discard(&folder).unwrap();
        assert!(!folder.exists());
    }
}
