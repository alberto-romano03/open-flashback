//! The dialogs of Windows for folders and files.

use std::env;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};
use std::process::{self, Command};

use flashback_ports::sharing::{FileKind, FolderPicker, ShareError};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows::core::{HSTRING, w};

pub struct WindowsFolderPicker;

impl FolderPicker for WindowsFolderPicker {
    fn pick(&self, title: &str) -> Result<Option<PathBuf>, ShareError> {
        pick(title, Wanted::Folder)
    }

    fn pick_file(&self, title: &str, kind: FileKind) -> Result<Option<PathBuf>, ShareError> {
        pick(title, Wanted::File(kind))
    }

    fn save_file(
        &self,
        title: &str,
        kind: FileKind,
        name: &str,
    ) -> Result<Option<PathBuf>, ShareError> {
        pick(title, Wanted::NewFile(kind, name))
    }

    fn show(&self, folder: &Path) -> Result<(), ShareError> {
        // Without the full path, a program of that name next to the app
        // would be started instead.
        let windows = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let started = Command::new(Path::new(&windows).join("explorer.exe"))
            .arg(folder)
            .spawn();
        started
            .map(drop)
            .map_err(|error| ShareError::Failed(error.to_string()))
    }
}

#[derive(Clone, Copy)]
enum Wanted<'a> {
    Folder,
    File(FileKind),
    /// A place for one, with this name as the suggestion. Windows asks before
    /// it replaces a file.
    NewFile(FileKind, &'a str),
}

/// What the list in the dialog shows. An old file may have other endings than
/// a new one.
fn file_type(kind: FileKind, old: bool) -> COMDLG_FILTERSPEC {
    let (name, endings) = match kind {
        FileKind::Filter if old => (w!("PNG"), w!("*.png;*.lut")),
        FileKind::Filter => (w!("PNG"), w!("*.png")),
        FileKind::Font => (w!("TTF, OTF"), w!("*.ttf;*.otf")),
        FileKind::Photo if old => (w!("JPEG"), w!("*.jpg;*.jpeg")),
        FileKind::Photo => (w!("JPEG"), w!("*.jpg")),
    };
    COMDLG_FILTERSPEC {
        pszName: name,
        pszSpec: endings,
    }
}

/// Must run on a thread of its own, because it starts COM there.
#[allow(unsafe_code)]
fn pick(title: &str, wanted: Wanted<'_>) -> Result<Option<PathBuf>, ShareError> {
    // SAFETY: COM is started first and stopped last on this thread, and
    // every COM object is gone before that, because `ask` owns them.
    let result = unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
            .ok()
            .map_err(failed)?;
        let result = ask(title, wanted);
        CoUninitialize();
        result
    };
    match result {
        Ok(path) => Ok(Some(path)),
        Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
        Err(error) => Err(failed(error)),
    }
}

fn failed(error: windows::core::Error) -> ShareError {
    ShareError::Failed(error.message())
}

/// Our window, if it is in front, so that the dialog stays above it.
#[allow(unsafe_code)]
fn own_window() -> Option<HWND> {
    // SAFETY: Windows accepts any window handle here, even an old one.
    unsafe {
        let window = GetForegroundWindow();
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        (owner == process::id()).then_some(window)
    }
}

/// # Safety
///
/// COM must be running on this thread.
#[allow(unsafe_code)]
unsafe fn ask(title: &str, wanted: Wanted<'_>) -> windows::core::Result<PathBuf> {
    // SAFETY: the caller started COM, and all arguments outlive the calls.
    // The path is copied before it is released, once.
    unsafe {
        let kind = match wanted {
            Wanted::Folder | Wanted::File(_) => &FileOpenDialog,
            Wanted::NewFile(..) => &FileSaveDialog,
        };
        let dialog: IFileDialog = CoCreateInstance(kind, None, CLSCTX_ALL)?;
        let options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST;
        match wanted {
            Wanted::Folder => dialog.SetOptions(options | FOS_PICKFOLDERS)?,
            Wanted::File(kind) => {
                dialog.SetOptions(options | FOS_FILEMUSTEXIST)?;
                dialog.SetFileTypes(&[file_type(kind, true)])?;
            }
            Wanted::NewFile(kind, name) => {
                dialog.SetOptions(options)?;
                dialog.SetFileTypes(&[file_type(kind, false)])?;
                dialog.SetDefaultExtension(match kind {
                    FileKind::Filter => w!("png"),
                    FileKind::Font => w!("ttf"),
                    FileKind::Photo => w!("jpg"),
                })?;
                dialog.SetFileName(&HSTRING::from(name))?;
            }
        }
        dialog.SetTitle(&HSTRING::from(title))?;
        dialog.Show(own_window())?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let chosen = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.as_ptr().cast_const().cast()));
        Ok(chosen)
    }
}
