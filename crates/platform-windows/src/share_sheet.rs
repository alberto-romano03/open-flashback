//! The share window of Windows: people nearby, mail and other apps.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::thread;

use flashback_ports::sharing::{ShareError, ShareSheet};
use windows::ApplicationModel::DataTransfer::{
    DataPackage, DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible};
use windows::core::{AgileReference, BOOL, HSTRING, Interface as _, Ref};
use windows_collections::IIterable;

use file_list::Files;

pub struct WindowsShareSheet {
    folder: PathBuf,
    /// Answers the question of Windows for the files that were shared last.
    handler: Mutex<Option<i64>>,
}

impl WindowsShareSheet {
    /// Files that exist only to be shared are kept in `folder`. Those of the
    /// last time are deleted now.
    pub fn new(folder: PathBuf) -> Self {
        let sheet = Self {
            folder,
            handler: Mutex::default(),
        };
        sheet.tidy_up();
        sheet
    }

    fn tidy_up(&self) {
        // Another app may still be reading one of them. Then the next time will do.
        if let Err(error) = fs::remove_dir_all(&self.folder)
            && error.kind() != ErrorKind::NotFound
        {
            tracing::warn!(%error, "files that were shared are still there");
        }
    }

    fn open(&self, window: HWND, title: &str, files: &[PathBuf]) -> windows::core::Result<()> {
        let windows = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        // SAFETY: the window belongs to this thread, so it exists.
        #[allow(unsafe_code)]
        let manager: DataTransferManager = unsafe { windows.GetForWindow(window)? };
        let mut handler = self.handler.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(older) = handler.take() {
            manager.RemoveDataRequested(older)?;
        }
        let (title, files) = (HSTRING::from(title), files.to_vec());
        *handler = Some(manager.DataRequested(&TypedEventHandler::new(
            move |_, event: Ref<DataRequestedEventArgs>| answer(event.ok()?, &title, &files),
        ))?);
        // SAFETY: as above.
        #[allow(unsafe_code)]
        unsafe {
            windows.ShowShareUIForWindow(window)
        }
    }
}

impl ShareSheet for WindowsShareSheet {
    fn folder(&self) -> Result<PathBuf, ShareError> {
        self.tidy_up();
        fs::create_dir_all(&self.folder)
            .map_err(|error| ShareError::Failed(format!("{}: {error}", self.folder.display())))?;
        Ok(self.folder.clone())
    }

    fn show(&self, title: &str, files: &[PathBuf]) -> Result<(), ShareError> {
        let window = own_window()
            .ok_or_else(|| ShareError::Failed("this thread has no window".to_owned()))?;
        self.open(window, title, files)
            .map_err(|error| ShareError::Failed(error.message()))
    }
}

/// Windows wants to know what is shared.
fn answer(
    event: &DataRequestedEventArgs,
    title: &HSTRING,
    files: &[PathBuf],
) -> windows::core::Result<()> {
    let request = event.Request()?;
    let data = request.Data()?;
    // Without a title Windows shows an error.
    data.Properties()?.SetTitle(title)?;
    // Opening many files takes a while, and this is the thread of the window.
    let later = request.GetDeferral()?;
    let files = files.to_vec();
    thread::spawn(move || {
        let result = add_files(&data, &files).or_else(|error| {
            tracing::error!(%error, "the photos could not be shared");
            request.FailWithDisplayText(&error.message().into())
        });
        if let Err(error) = result.and_then(|()| later.Complete()) {
            tracing::error!(%error, "Windows does not wait for the photos any more");
        }
    });
    Ok(())
}

fn add_files(data: &DataPackage, files: &[PathBuf]) -> windows::core::Result<()> {
    let open = |file: &PathBuf| {
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(file.as_path()))?.join()?;
        AgileReference::new(&file.cast::<IStorageItem>()?)
    };
    let files = files
        .iter()
        .map(open)
        .collect::<windows::core::Result<Vec<_>>>()?;
    let list: IIterable<IStorageItem> = Files(files.into()).into();
    // Other apps get copies; they cannot change the photos of the library.
    data.SetStorageItems(&list, true)
}

/// The window of this thread that can be seen. Unlike the one in front it is
/// there even if the user has gone to another app.
#[allow(unsafe_code)]
fn own_window() -> Option<HWND> {
    unsafe extern "system" fn first_visible(window: HWND, found: LPARAM) -> BOOL {
        // SAFETY: Windows hands over a window that exists, and the pointer
        // from below, which is valid until `EnumThreadWindows` returns.
        unsafe {
            if !IsWindowVisible(window).as_bool() {
                return true.into();
            }
            *(found.0 as *mut Option<HWND>) = Some(window);
        }
        false.into()
    }
    let mut found: Option<HWND> = None;
    // SAFETY: `found` outlives the call, and nobody else uses it meanwhile.
    unsafe {
        // `false` only means that the search ended early.
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(first_visible),
            LPARAM(&raw mut found as isize),
        );
    }
    found
}

mod file_list {
    #![allow(unsafe_code, reason = "`implement` writes unsafe code for us")]

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows::Storage::IStorageItem;
    use windows::Win32::Foundation::E_BOUNDS;
    use windows::core::{AgileReference, implement};
    use windows_collections::{IIterable, IIterable_Impl, IIterator, IIterator_Impl};

    /// A list for Windows. The one of the library takes only types that are
    /// marked as safe for all threads, and files are not.
    #[implement(IIterable<IStorageItem>)]
    pub(super) struct Files(pub(super) Arc<[AgileReference<IStorageItem>]>);

    impl IIterable_Impl<IStorageItem> for Files_Impl {
        fn First(&self) -> windows::core::Result<IIterator<IStorageItem>> {
            let next = AtomicUsize::new(0);
            Ok(FilesIterator(self.0.clone(), next).into())
        }
    }

    /// The files, and which one is next.
    #[implement(IIterator<IStorageItem>)]
    struct FilesIterator(Arc<[AgileReference<IStorageItem>]>, AtomicUsize);

    impl IIterator_Impl<IStorageItem> for FilesIterator_Impl {
        fn Current(&self) -> windows::core::Result<IStorageItem> {
            let file = self.0.get(self.1.load(Ordering::Relaxed));
            file.ok_or_else(|| windows::core::Error::from(E_BOUNDS))?
                .resolve()
        }

        fn HasCurrent(&self) -> windows::core::Result<bool> {
            Ok(self.1.load(Ordering::Relaxed) < self.0.len())
        }

        fn MoveNext(&self) -> windows::core::Result<bool> {
            self.1.fetch_add(1, Ordering::Relaxed);
            self.HasCurrent()
        }

        fn GetMany(&self, items: &mut [Option<IStorageItem>]) -> windows::core::Result<u32> {
            let mut count = 0;
            for item in items {
                if !self.HasCurrent()? {
                    break;
                }
                *item = Some(self.Current()?);
                self.MoveNext()?;
                count += 1;
            }
            Ok(count)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_gets_all_files() {
        let folder = tempfile::tempdir().unwrap();
        let paths: Vec<_> = ["1.jpg", "2.jpg", "3.jpg"]
            .map(|name| folder.path().join(name))
            .into();
        for path in &paths {
            fs::write(path, "photo").unwrap();
        }
        let data = DataPackage::new().unwrap();
        add_files(&data, &paths).unwrap();
        let items = data.GetView().unwrap().GetStorageItemsAsync().unwrap();
        let items = items.join().unwrap();
        let names: Vec<_> = items
            .into_iter()
            .map(|item| item.Name().unwrap().to_string_lossy())
            .collect();
        assert_eq!(names, ["1.jpg", "2.jpg", "3.jpg"]);

        let gone = folder.path().join("gone.jpg");
        assert!(add_files(&data, &[gone]).is_err());
    }

    /// Opens the real one for a few seconds:
    /// `cargo test -p flashback-platform-windows share_window -- --ignored`
    #[test]
    #[ignore = "shows a window"]
    #[allow(unsafe_code)]
    fn the_share_window_opens() {
        use std::sync::Arc;
        use std::time::{Duration, Instant};
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
            WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
        };
        use windows::core::w;

        let folder = tempfile::tempdir().unwrap();
        let photo = folder.path().join("photo.jpg");
        fs::write(&photo, "photo").unwrap();
        let sheet = WindowsShareSheet::new(folder.path().join("shared"));
        assert!(sheet.show("Roll", &[]).is_err(), "there is no window yet");
        // SAFETY: the window is made and destroyed on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
            let (class, title) = (w!("STATIC"), w!("Test of the share window"));
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                title,
                style,
                200,
                200,
                600,
                400,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let windows =
                windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()
                    .unwrap();
            let manager: DataTransferManager = windows.GetForWindow(window).unwrap();
            let titles = Arc::new(Mutex::new(Vec::new()));
            // Twice, because the second time must replace the first.
            for title in ["First roll", "Second roll"] {
                sheet.show(title, std::slice::from_ref(&photo)).unwrap();
                // Runs after the handler of the sheet, so it sees the answer.
                let seen = titles.clone();
                let listener = manager
                    .DataRequested(&TypedEventHandler::new(
                        move |_, event: Ref<DataRequestedEventArgs>| {
                            let data = event.ok()?.Request()?.Data()?;
                            let title = data.Properties()?.Title()?.to_string_lossy();
                            seen.lock().unwrap().push(title);
                            Ok(())
                        },
                    ))
                    .unwrap();
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(3) {
                    let mut message = MSG::default();
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&message);
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                manager.RemoveDataRequested(listener).unwrap();
            }
            DestroyWindow(window).unwrap();
            assert_eq!(*titles.lock().unwrap(), ["First roll", "Second roll"]);
        }
    }

    #[test]
    fn the_folder_is_empty_every_time() {
        let temp = tempfile::tempdir().unwrap();
        let sheet = WindowsShareSheet::new(temp.path().join("shared"));
        assert!(!temp.path().join("shared").exists());
        for _ in 0..2 {
            let folder = sheet.folder().unwrap();
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
            fs::write(folder.join("roll.zip"), "photos").unwrap();
        }
        WindowsShareSheet::new(temp.path().join("shared"));
        assert!(!temp.path().join("shared").exists());
    }
}
