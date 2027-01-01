//! Choosing files and folders through the system, and showing them.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};

use flashback_ports::sharing::{FileKind, FolderPicker, ShareError};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSURL};
use objc2_ui_kit::{UIDocumentPickerDelegate, UIDocumentPickerViewController};
use objc2_uniform_type_identifiers::{UTTypeFolder, UTTypeFont, UTTypeJPEG, UTTypePNG};

use crate::main_thread::{front, on_main};
use crate::rules::{files_address, free_name};
use crate::system::open;

pub struct IosFolders {
    /// What the app Files shows of this app.
    documents: PathBuf,
}

fn failed(reason: &str) -> ShareError {
    ShareError::Failed(reason.to_owned())
}

struct Question {
    wanted: Wanted,
    answer: Sender<Option<PathBuf>>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and there is no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OpenFlashbackPicker"]
    #[ivars = Question]
    struct PickerDelegate;

    unsafe impl NSObjectProtocol for PickerDelegate {}

    unsafe impl UIDocumentPickerDelegate for PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &UIDocumentPickerViewController, files: &NSArray<NSURL>) {
            let path = files.firstObject().and_then(|file| {
                if matches!(self.ivars().wanted, Wanted::Folder) {
                    allow(&file);
                }
                file.path()
            });
            let _ = self
                .ivars()
                .answer
                .send(path.map(|path| PathBuf::from(path.to_string())));
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _picker: &UIDocumentPickerViewController) {
            let _ = self.ivars().answer.send(None);
        }
    }
);

impl PickerDelegate {
    fn new(main: MainThreadMarker, question: Question) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(question);
        // SAFETY: the usual way to start an NSObject.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// iOS does not hold on to it. Only used on the main thread.
    static PICKER: RefCell<Option<Retained<PickerDelegate>>> = const { RefCell::new(None) };
    /// The folder outside the app that it may use at the moment.
    static ALLOWED: RefCell<Option<Retained<NSURL>>> = const { RefCell::new(None) };
}

/// A folder of another app can be used only between these two calls. It is
/// needed until the export has ended, so until the next one is chosen.
fn allow(chosen: &Retained<NSURL>) {
    // SAFETY: each start is followed by one stop.
    unsafe {
        let started = chosen.startAccessingSecurityScopedResource();
        let before = ALLOWED.replace(started.then(|| chosen.clone()));
        if let Some(before) = before {
            before.stopAccessingSecurityScopedResource();
        }
    }
}

#[derive(Clone, Copy)]
enum Wanted {
    Folder,
    File(FileKind),
}

fn choose(wanted: Wanted) -> Result<Option<PathBuf>, ShareError> {
    let (sender, answer) = mpsc::channel();
    let opened = on_main(move |main| {
        let front = front(main).ok_or_else(|| failed("the app has no window"))?;
        // SAFETY: constants of iOS.
        let kind = unsafe {
            match wanted {
                Wanted::Folder => UTTypeFolder,
                Wanted::File(FileKind::Filter) => UTTypePNG,
                Wanted::File(FileKind::Font) => UTTypeFont,
                Wanted::File(FileKind::Photo) => UTTypeJPEG,
            }
        };
        let picker = UIDocumentPickerViewController::initForOpeningContentTypes_asCopy(
            UIDocumentPickerViewController::alloc(main),
            &NSArray::from_slice(&[kind]),
            // A copy of a file can be read without further permissions.
            matches!(wanted, Wanted::File(_)),
        );
        // Swiped away it may not say so, and the app would wait forever.
        picker.setModalInPresentation(true);
        let delegate = PickerDelegate::new(
            main,
            Question {
                wanted,
                answer: sender,
            },
        );
        picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        PICKER.set(Some(delegate));
        front.presentViewController_animated_completion(&picker, true, None);
        Ok(())
    });
    opened.unwrap_or_else(|| Err(failed("iOS did not open the app Files")))?;
    let chosen = answer.recv();
    on_main(|_| PICKER.set(None));
    chosen.map_err(|_| failed("iOS did not answer"))
}

impl IosFolders {
    pub fn new(documents: PathBuf) -> Self {
        Self { documents }
    }
}

impl FolderPicker for IosFolders {
    fn pick(&self, _title: &str) -> Result<Option<PathBuf>, ShareError> {
        choose(Wanted::Folder)
    }

    fn pick_file(&self, _title: &str, kind: FileKind) -> Result<Option<PathBuf>, ShareError> {
        choose(Wanted::File(kind))
    }

    /// Without a question, because iOS would want the finished file first. The
    /// app says where it is.
    fn save_file(
        &self,
        _title: &str,
        _kind: FileKind,
        name: &str,
    ) -> Result<Option<PathBuf>, ShareError> {
        let folder = self.documents.join("Exported");
        fs::create_dir_all(&folder).map_err(|error| ShareError::Failed(error.to_string()))?;
        Ok(Some(free_name(&folder, name)))
    }

    fn show(&self, folder: &Path) -> Result<(), ShareError> {
        let folder = folder.to_str();
        let folder = folder.ok_or_else(|| failed("its name cannot be used"))?;
        open(files_address(folder))
    }
}
