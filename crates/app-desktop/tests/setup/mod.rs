//! A temporary library with the real storage and JPEG code.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]
#![allow(dead_code, reason = "not every test needs every helper")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flashback_adapters::camera_http::HttpCamera;
use flashback_adapters::export_fs::FsExporter;
use flashback_adapters::fake::{
    Behaviour, FakeCamera, FakeFile, FakeFilters, FakeNotifier, FakeTokens, FastClock,
    MemoryNetworks, MemoryTokens,
};
use flashback_adapters::fonts_fs::FsFonts;
use flashback_adapters::jpeg::JpegCodec;
use flashback_adapters::library_fs::FsRollStore;
use flashback_adapters::settings_fs::FsSettings;
use flashback_adapters::thumb_cache::FsThumbnailCache;
use flashback_core::app::{CameraServices, Services};
use flashback_core::library::{new_roll, record_download};
use flashback_core::protocol::http::{CameraInfo, RollParams};
use flashback_core::protocol::media::{MediaKind, RemoteFile};
use flashback_ports::datetime::LocalDateTime;
use flashback_ports::library::{Roll, RollFolder, RollId, RollStore as _};
use flashback_ports::sharing::{FileKind, FolderPicker, PhotoGallery, ShareError, ShareSheet};
use flashback_ports::trash::{Trash, TrashError};

/// Always chooses the same folder, or none if it does not exist.
struct TestFolders(PathBuf);

impl FolderPicker for TestFolders {
    fn pick(&self, _title: &str) -> Result<Option<PathBuf>, ShareError> {
        Ok(self.0.is_dir().then(|| self.0.clone()))
    }

    fn pick_file(&self, _title: &str, _kind: FileKind) -> Result<Option<PathBuf>, ShareError> {
        let note = self.0.with_file_name("picked.txt");
        Ok(fs::read_to_string(note).ok().map(PathBuf::from))
    }

    fn save_file(
        &self,
        _title: &str,
        _kind: FileKind,
        name: &str,
    ) -> Result<Option<PathBuf>, ShareError> {
        Ok(self.0.is_dir().then(|| self.0.join(name)))
    }

    /// Leaves a note instead of opening a window.
    fn show(&self, folder: &Path) -> Result<(), ShareError> {
        let note = self.0.with_file_name("shown.txt");
        fs::write(note, folder.to_string_lossy().as_bytes())
            .map_err(|error| ShareError::Failed(error.to_string()))
    }
}

/// Remembers what was shared last.
pub struct TestShareSheet {
    folder: PathBuf,
    pub shared: Mutex<Option<(String, Vec<PathBuf>)>>,
}

impl ShareSheet for TestShareSheet {
    fn folder(&self) -> Result<PathBuf, ShareError> {
        Ok(self.folder.clone())
    }

    fn show(&self, title: &str, files: &[PathBuf]) -> Result<(), ShareError> {
        *self.shared.lock().unwrap() = Some((title.to_owned(), files.to_vec()));
        Ok(())
    }
}

/// A folder in place of the pictures of a phone.
struct TestGallery(PathBuf);

impl PhotoGallery for TestGallery {
    fn add(&self, photo: &Path, name: &str) -> Result<(), ShareError> {
        fs::create_dir_all(&self.0)
            .and_then(|()| fs::copy(photo, self.0.join(name)))
            .map(|_| ())
            .map_err(|error| ShareError::Failed(error.to_string()))
    }
}

/// Deletes for real, inside the temporary folder.
struct TestTrash;

impl Trash for TestTrash {
    fn discard(&self, path: &Path) -> Result<(), TrashError> {
        let removed = if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        removed.map_err(|error| TrashError::Failed(error.to_string()))
    }
}

pub struct Setup {
    pub folder: tempfile::TempDir,
    pub store: Arc<FsRollStore>,
    pub services: Services,
    pub camera: FakeCamera,
    pub notifier: Arc<FakeNotifier>,
    pub clock: Arc<FastClock>,
    pub share_sheet: Arc<TestShareSheet>,
}

/// The key that owns the simulated camera.
pub const OWNER: [u8; 16] = *b"key-of-this-test";

pub fn raw_file(number: usize) -> FakeFile {
    let bytes = [b"II*\0".to_vec(), vec![number as u8; 200_000]].concat();
    FakeFile {
        name: format!("SN_{number}.DNG"),
        bytes: bytes.into(),
    }
}

pub fn jpg_file(number: usize) -> FakeFile {
    FakeFile {
        name: format!("SN_{number}.JPG"),
        bytes: golden("scene1.jpg").into(),
    }
}

pub fn setup() -> Setup {
    let folder = tempfile::tempdir().unwrap();
    let store = Arc::new(FsRollStore::new(folder.path().join("rolls")));
    let camera = FakeCamera::start(Behaviour::default()).unwrap();
    let today = LocalDateTime::new((2026, 8, 15), (12, 0, 0), 0).unwrap();
    let notifier = Arc::new(FakeNotifier::default());
    let clock = Arc::new(FastClock::new(today));
    let share_sheet = Arc::new(TestShareSheet {
        folder: folder.path().join("shared"),
        shared: Mutex::default(),
    });
    let services = Services {
        store: store.clone(),
        codec: Arc::new(JpegCodec),
        filters: Arc::new(FakeFilters),
        fonts: Arc::new(FsFonts::new(folder.path().join("fonts"))),
        thumbnails: Arc::new(FsThumbnailCache::new(folder.path().join("cache"))),
        trash: Arc::new(TestTrash),
        folders: Arc::new(TestFolders(folder.path().join("exports"))),
        exporter: Arc::new(FsExporter),
        gallery: Some(Arc::new(TestGallery(folder.path().join("gallery")))),
        share_sheet: share_sheet.clone(),
        settings: Arc::new(FsSettings::new(folder.path().join("settings.json"))),
        notifier: notifier.clone(),
        camera: CameraServices {
            bluetooth: Arc::new(camera.clone()),
            web: Arc::new(HttpCamera::at(camera.address())),
            wifi: Some(Arc::new(camera.clone())),
            clock: clock.clone(),
            tokens: Arc::new(MemoryTokens::default()),
            new_tokens: Arc::new(FakeTokens::default()),
            networks: Arc::new(MemoryNetworks::default()),
        },
    };
    Setup {
        folder,
        store,
        services,
        camera,
        notifier,
        clock,
        share_sheet,
    }
}

pub fn golden(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    fs::read(folder.join(name)).unwrap()
}

impl Setup {
    /// A Gold roll with photos `1.JPG`, `2.JPG` and so on.
    pub fn add_roll(&self, day: u8, photos: usize) -> RollId {
        let info = CameraInfo::parse(br#"{"serialNumber":"123456789"}"#).unwrap();
        let params = RollParams {
            film_type_name: Some("#flashbackgold".to_owned()),
            ..RollParams::default()
        };
        let taken = LocalDateTime::new((2026, 8, day), (12, 0, 0), 0).unwrap();
        let id = RollId::new(&format!("123456789_202608{day:02}")).unwrap();
        let mut roll = new_roll(&info, &params, taken);
        for number in 1..=photos {
            let name = format!("{number}.JPG");
            let file = RemoteFile {
                kind: MediaKind::Jpg,
                name,
                size: None,
            };
            record_download(&mut roll, &file, true);
        }
        self.store.save(&id, &roll).unwrap();
        for number in 1..=photos {
            fs::write(self.jpg(&id, number), golden("scene1.jpg")).unwrap();
        }
        id
    }

    pub fn jpg(&self, id: &RollId, number: usize) -> PathBuf {
        self.store
            .file_path(id, RollFolder::Jpg, &format!("{number}.JPG"))
            .unwrap()
    }

    pub fn roll(&self, id: &RollId) -> Roll {
        self.store.load(id).unwrap().unwrap()
    }

    pub fn developed_files(&self, id: &RollId) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.store.roll_dir(id).join("Developed"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}
