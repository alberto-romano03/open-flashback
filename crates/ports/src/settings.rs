//! What the user chose about the app itself.

use std::path::PathBuf;

/// How the app looks and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The camera whose colours the app wears, by the number of its variant.
    pub camera: u8,
    pub dark: bool,
    /// New rolls can be developed only a day after they arrived.
    pub film_mode: bool,
    /// Tell when such a roll is ready.
    pub notify: bool,
    /// Print year and month on the photos when they are developed.
    pub date_stamp: bool,
    /// Folders that the user chose for new rolls, the current one first. Empty
    /// as long as the app uses its own choice.
    pub photo_folders: Vec<PathBuf>,
    /// Folder that the user chose for the filters.
    pub filter_folder: Option<PathBuf>,
}

impl Default for Settings {
    /// White with a teal strap, like the first version of the app.
    fn default() -> Self {
        Self {
            camera: 3,
            dark: false,
            film_mode: false,
            notify: false,
            date_stamp: false,
            photo_folders: Vec::new(),
            filter_folder: None,
        }
    }
}

pub trait SettingsStore: Send + Sync {
    /// The defaults if nothing was saved or it cannot be read.
    fn load(&self) -> Settings;

    fn save(&self, settings: &Settings) -> Result<(), SettingsError>;
}

#[derive(Debug, thiserror::Error)]
#[error("the settings cannot be stored: {0}")]
pub struct SettingsError(pub String);
