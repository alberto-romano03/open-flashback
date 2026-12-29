//! Keeps the settings in a small JSON file.

use std::fs;
use std::path::PathBuf;

use flashback_ports::settings::{Settings, SettingsError, SettingsStore};
use serde_json::{Value, json};

pub struct FsSettings {
    file: PathBuf,
}

impl FsSettings {
    pub fn new(file: PathBuf) -> Self {
        Self { file }
    }
}

impl SettingsStore for FsSettings {
    fn load(&self) -> Settings {
        let defaults = Settings::default();
        let values: Value = fs::read(&self.file)
            .ok()
            .and_then(|content| serde_json::from_slice(&content).ok())
            .unwrap_or_default();
        let flag = |name: &str, default| values[name].as_bool().unwrap_or(default);
        Settings {
            camera: values["camera"]
                .as_u64()
                .and_then(|camera| camera.try_into().ok())
                .unwrap_or(defaults.camera),
            dark: flag("dark", defaults.dark),
            film_mode: flag("filmMode", defaults.film_mode),
            notify: flag("notify", defaults.notify),
            date_stamp: flag("dateStamp", defaults.date_stamp),
            photo_folders: values["photoFolders"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|folder| folder.as_str().map(PathBuf::from))
                .collect(),
            filter_folder: values["filterFolder"].as_str().map(PathBuf::from),
        }
    }

    fn save(&self, settings: &Settings) -> Result<(), SettingsError> {
        let failed = |error: std::io::Error| SettingsError(error.to_string());
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder).map_err(failed)?;
        }
        let values = json!({
            "camera": settings.camera,
            "dark": settings.dark,
            "filmMode": settings.film_mode,
            "notify": settings.notify,
            "dateStamp": settings.date_stamp,
            "photoFolders": settings.photo_folders,
            "filterFolder": settings.filter_folder,
        });
        let temp = self.file.with_extension("tmp");
        fs::write(&temp, values.to_string()).map_err(failed)?;
        fs::rename(temp, &self.file).map_err(failed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_survives_damage() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("new").join("settings.json");
        let store = FsSettings::new(file.clone());
        assert_eq!(store.load(), Settings::default());
        let settings = Settings {
            camera: 7,
            dark: true,
            film_mode: true,
            notify: false,
            date_stamp: true,
            photo_folders: vec![r"D:\Fotos".into(), "C:/Città".into()],
            filter_folder: Some(r"D:\Filtri".into()),
        };
        store.save(&settings).unwrap();
        assert_eq!(store.load(), settings);
        fs::write(&file, r#"{"camera":999,"dark":true}"#).unwrap();
        let repaired = Settings {
            dark: true,
            ..Settings::default()
        };
        assert_eq!(store.load(), repaired);
        fs::write(&file, "damaged").unwrap();
        assert_eq!(store.load(), Settings::default());
    }
}
