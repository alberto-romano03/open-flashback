//! Finds the filters in a folder where the user puts them.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use flashback_ports::filters::{
    Adjustments, Effects, FilterDetails, FilterStore, OwnFilter, Recipe,
};
use serde_json::{Map, Value};

/// Real filters have less than 1 MB.
const LARGEST: u64 = 16 * 1024 * 1024;
const LARGEST_DETAILS: u64 = 256 * 1024;

pub struct FsFilters {
    folder: RwLock<PathBuf>,
}

/// A picture in the folder.
struct Entry {
    /// In small letters.
    name: String,
    /// Without `.png` and `.lut`.
    id: String,
    path: PathBuf,
    details: Option<PathBuf>,
}

impl FsFilters {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder: RwLock::new(folder),
        }
    }

    /// Everything that may be a filter, sorted by name.
    fn entries(&self) -> io::Result<Vec<Entry>> {
        let files = match fs::read_dir(self.folder()) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            files => files?,
        };
        let (mut pictures, mut details) = (Vec::new(), HashMap::new());
        for file in files {
            let path = file?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let small = name.to_lowercase();
            if small.starts_with('.') {
                // Some systems keep notes of their own in such files.
            } else if small.ends_with(".json") {
                details.insert(small, path);
            } else if ENDINGS.iter().any(|end| small.ends_with(end)) {
                pictures.push((small, without_endings(&name).to_owned(), path));
            }
        }
        // `gold 2.png` belongs after `gold.png`.
        pictures.sort_by_cached_key(|(name, id, _)| (id.to_lowercase(), name.clone()));
        let entries = pictures.into_iter().map(|(name, id, path)| {
            let short = format!("{}.json", id.to_lowercase());
            let long = Path::new(&name).with_extension("json");
            let details = details
                .get(&short)
                .or_else(|| details.get(&*long.to_string_lossy()))
                .cloned();
            Entry {
                name,
                id,
                path,
                details,
            }
        });
        Ok(entries.collect())
    }
}

const ENDINGS: [&str; 2] = [".png", ".lut"];

/// `Gold.lut.png` is called `Gold`.
fn without_endings(name: &str) -> &str {
    let mut short = name;
    while let Some((stem, end)) = short.rsplit_once('.')
        && !stem.is_empty()
        && ["png", "lut"]
            .iter()
            .any(|known| end.eq_ignore_ascii_case(known))
    {
        short = stem;
    }
    short
}

/// `gold.png` comes before all others, then the first one in the alphabet,
/// such as `Flashback Gold.lut.png`.
fn best<'a>(entries: &'a [Entry], word: &str) -> Option<&'a Entry> {
    let exact = format!("{word}.png");
    entries
        .iter()
        .filter(|entry| entry.details.is_none() && entry.name.contains(word))
        .min_by_key(|entry| (entry.name != exact, &entry.name))
}

fn read(file: &Path, largest: u64) -> io::Result<Vec<u8>> {
    if fs::metadata(file)?.len() > largest {
        return Err(io::Error::from(ErrorKind::FileTooLarge));
    }
    fs::read(file)
}

/// The object in a file. People write these files too, so it may be anything.
fn read_object(file: &Path) -> Option<Map<String, Value>> {
    let bytes = read(file, LARGEST_DETAILS)
        .inspect_err(|error| tracing::warn!(%error, "the details of a filter cannot be read"))
        .ok()?;
    // Some editors put this mark in front.
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes)
        .inspect_err(|error| tracing::warn!(%error, "the details of a filter are damaged"))
        .ok()
}

/// Every value that makes no sense is left out.
fn read_details(file: &Path) -> FilterDetails {
    let values = read_object(file).unwrap_or_default();
    let text = |name: &str| {
        let text = values.get(name).and_then(Value::as_str);
        text.unwrap_or_default().trim().to_owned()
    };
    let strength = values.get("strength").and_then(Value::as_f64);
    FilterDetails {
        name: text("name"),
        description: text("description"),
        author: text("author"),
        // `as` keeps the value between 0 and 255.
        strength: strength.map_or(100, |value| (value.round() as u8).min(100)),
        black_and_white: values.get("blackAndWhite") == Some(&Value::Bool(true)),
        effects: values.get("effects").map(read_effects).unwrap_or_default(),
        recipe: values
            .get("recipe")
            .and_then(Value::as_object)
            .map(read_recipe),
    }
}

/// The names of all effects, in the order in which the app shows them.
fn effects(effects: &mut Effects) -> [(&'static str, &mut bool); 5] {
    [
        ("bloom", &mut effects.bloom),
        ("aberration", &mut effects.aberration),
        ("vignette", &mut effects.vignette),
        ("halation", &mut effects.halation),
        ("grain", &mut effects.grain),
    ]
}

fn read_effects(value: &Value) -> Effects {
    let names = value.as_array().map(Vec::as_slice).unwrap_or_default();
    let mut found = Effects::default();
    for (name, on) in effects(&mut found) {
        *on = names.iter().any(|value| value == name);
    }
    found
}

fn adjustments(values: &mut Adjustments) -> [(&'static str, &mut i8); 8] {
    [
        ("exposure", &mut values.exposure),
        ("contrast", &mut values.contrast),
        ("highlights", &mut values.highlights),
        ("shadows", &mut values.shadows),
        ("blackPoint", &mut values.black_point),
        ("saturation", &mut values.saturation),
        ("temperature", &mut values.temperature),
        ("tint", &mut values.tint),
    ]
}

fn read_recipe(values: &Map<String, Value>) -> Recipe {
    let mut found = Adjustments::default();
    for (name, amount) in adjustments(&mut found) {
        let value = values.get(name).and_then(Value::as_f64).unwrap_or_default();
        // `as` keeps the value between -128 and 127.
        *amount = (value.round() as i8).clamp(-100, 100);
    }
    Recipe {
        from: values
            .get("from")
            .and_then(Value::as_str)
            .map(str::to_owned),
        adjustments: found,
    }
}

fn recipe(recipe: &Recipe) -> Value {
    let mut values = Map::new();
    values.insert("from".to_owned(), recipe.from.as_deref().into());
    for (name, amount) in adjustments(&mut recipe.adjustments.clone()) {
        values.insert(name.to_owned(), (*amount).into());
    }
    Value::Object(values)
}

/// Keeps what else is in the file.
fn write_details(file: &Path, details: &FilterDetails) -> io::Result<()> {
    let mut values = if file.exists() {
        read_object(file).unwrap_or_default()
    } else {
        Map::new()
    };
    for (name, value) in [
        ("name", Value::from(details.name.as_str())),
        ("description", details.description.as_str().into()),
        ("author", details.author.as_str().into()),
        ("strength", details.strength.into()),
        ("blackAndWhite", details.black_and_white.into()),
    ] {
        values.insert(name.to_owned(), value);
    }
    // Most filters have none of these.
    let names: Vec<_> = effects(&mut details.effects.clone())
        .into_iter()
        .filter(|(_, on)| **on)
        .map(|(name, _)| Value::from(name))
        .collect();
    if names.is_empty() {
        values.remove("effects");
    } else {
        values.insert("effects".to_owned(), names.into());
    }
    if let Some(made) = &details.recipe {
        values.insert("recipe".to_owned(), recipe(made));
    }
    let temp = file.with_extension("tmp");
    fs::write(&temp, format!("{:#}\n", Value::Object(values)))?;
    fs::rename(temp, file)
}

impl FilterStore for FsFilters {
    fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>> {
        let entries = self.entries()?;
        best(&entries, word)
            .map(|entry| read(&entry.path, LARGEST))
            .transpose()
    }

    fn own(&self, words: &[&str]) -> io::Result<Vec<OwnFilter>> {
        let entries = self.entries()?;
        let taken: Vec<_> = words
            .iter()
            .filter_map(|word| best(&entries, word).map(|entry| &entry.path))
            .collect();
        let mut own: Vec<OwnFilter> = Vec::new();
        for entry in &entries {
            let same = |other: &OwnFilter| other.id.to_lowercase() == entry.id.to_lowercase();
            if taken.contains(&&entry.path) || own.iter().any(same) {
                continue;
            }
            let modified = fs::metadata(&entry.path).and_then(|file| file.modified());
            own.push(OwnFilter {
                id: entry.id.clone(),
                file: entry.path.clone(),
                details_file: entry.details.clone(),
                changed: modified.ok(),
                details: entry
                    .details
                    .as_deref()
                    .map(read_details)
                    .unwrap_or_default(),
            });
        }
        Ok(own)
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        read(file, LARGEST)
    }

    fn add(&self, name: &str, picture: &[u8], details: &FilterDetails) -> io::Result<String> {
        self.create_folder()?;
        let (folder, entries) = (self.folder(), self.entries()?);
        let mut number = 1;
        let (id, details_file) = loop {
            let id = match number {
                1 => name.to_owned(),
                _ => format!("{name} {number}"),
            };
            let details_file = folder.join(format!("{id}.json"));
            let same = |entry: &Entry| entry.id.to_lowercase() == id.to_lowercase();
            if !details_file.exists() && !entries.iter().any(same) {
                break (id, details_file);
            }
            number += 1;
        };
        // The details come first: without them the filter could be taken for
        // that of a film.
        write_details(&details_file, details)?;
        let file = folder.join(format!("{id}.png"));
        let written = File::create_new(&file).and_then(|mut file| {
            file.write_all(picture)?;
            file.sync_all()
        });
        if let Err(error) = written {
            // Only what was made here: `create_new` leaves other files alone.
            if error.kind() != ErrorKind::AlreadyExists {
                let _ = fs::remove_file(&file);
            }
            let _ = fs::remove_file(&details_file);
            return Err(error);
        }
        Ok(id)
    }

    fn describe(&self, filter: &OwnFilter, details: &FilterDetails) -> io::Result<()> {
        // A file that is gone must not get details.
        fs::metadata(&filter.file)?;
        let file = filter.details_file.clone();
        let file =
            file.unwrap_or_else(|| filter.file.with_file_name(format!("{}.json", filter.id)));
        write_details(&file, details)
    }

    fn replace(
        &self,
        filter: &OwnFilter,
        picture: &[u8],
        details: &FilterDetails,
    ) -> io::Result<()> {
        self.describe(filter, details)?;
        self.write(&filter.file, picture)
    }

    fn write(&self, file: &Path, picture: &[u8]) -> io::Result<()> {
        // Nobody finds half a filter if something goes wrong.
        let mut temp = file.as_os_str().to_owned();
        temp.push(".tmp");
        let temp = PathBuf::from(temp);
        let written = File::create(&temp).and_then(|mut file| {
            file.write_all(picture)?;
            file.sync_all()
        });
        let written = written.and_then(|()| fs::rename(&temp, file));
        if written.is_err() {
            let _ = fs::remove_file(&temp);
        }
        written
    }

    fn folder(&self) -> PathBuf {
        let folder = self.folder.read().unwrap_or_else(PoisonError::into_inner);
        folder.clone()
    }

    fn use_folder(&self, folder: PathBuf) {
        *self.folder.write().unwrap_or_else(PoisonError::into_inner) = folder;
    }

    fn create_folder(&self) -> io::Result<()> {
        fs::create_dir_all(self.folder())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_by_a_word_in_their_name() {
        let folder = tempfile::tempdir().unwrap();
        let filters = FsFilters::new(folder.path().join("filters"));
        assert_eq!(filters.find("gold").unwrap(), None, "no folder");

        let put = |name: &str| fs::write(folder.path().join("filters").join(name), name).unwrap();
        filters.create_folder().unwrap();
        for name in ["README.md", "gold.txt", "Flashback Gold.lut.PNG"] {
            put(name);
        }
        let found = |word| {
            let bytes = filters.find(word).unwrap();
            bytes.map(|bytes| String::from_utf8(bytes).unwrap())
        };
        assert_eq!(found("gold").as_deref(), Some("Flashback Gold.lut.PNG"));
        assert_eq!(found("mono"), None);
        put("Mono.png.lut");
        assert_eq!(found("mono").as_deref(), Some("Mono.png.lut"));
        put("another gold.png");
        assert_eq!(found("gold").as_deref(), Some("another gold.png"));
        put("gold.png");
        assert_eq!(found("gold").as_deref(), Some("gold.png"));

        let other = folder.path().join("a").join("b");
        filters.use_folder(other.clone());
        assert_eq!(found("gold"), None);
        filters.create_folder().unwrap();
        assert!(filters.folder() == other && other.is_dir());
    }

    fn ids(filters: &FsFilters) -> Vec<String> {
        let own = filters.own(&["gold", "beta"]).unwrap();
        own.into_iter().map(|filter| filter.id).collect()
    }

    #[test]
    fn filters_of_no_film_are_the_users_own() {
        let folder = tempfile::tempdir().unwrap();
        let filters = FsFilters::new(folder.path().join("filters"));
        assert_eq!(ids(&filters), [""; 0], "no folder");
        filters.create_folder().unwrap();
        let put = |name: &str, content: &str| {
            fs::write(folder.path().join("filters").join(name), content).unwrap();
        };
        for name in [
            "gold.png",
            "Beta.lut.png",
            "neutral.png",
            "Città.LUT.png",
            "a.txt",
            ".b.png",
        ] {
            put(name, name);
        }
        assert_eq!(ids(&filters), ["Città", "neutral"]);
        put("Gold Coast.png", "");
        assert_eq!(
            ids(&filters),
            ["Città", "Gold Coast", "neutral"],
            "Gold has another file"
        );

        // With details, a filter is never taken for that of a film.
        put("Golden.lut.png", "");
        put("golden.json", "{}");
        put("gold.json", "no details");
        assert_eq!(filters.find("gold").unwrap().unwrap(), b"");
        assert_eq!(ids(&filters), ["Città", "gold", "Golden", "neutral"]);
        let own = filters.own(&["gold"]).unwrap();
        assert_eq!(
            own[2].details,
            FilterDetails::default(),
            "damaged, but usable"
        );
    }

    #[test]
    fn details_written_by_hand_may_be_odd() {
        let folder = tempfile::tempdir().unwrap();
        let filters = FsFilters::new(folder.path().to_owned());
        fs::write(folder.path().join("a.png"), "").unwrap();
        let details = |text: &str| {
            fs::write(folder.path().join("a.json"), text).unwrap();
            filters.own(&[]).unwrap().remove(0).details
        };
        let found =
            details("\u{feff}{\"name\": \" Sera \", \"strength\": 62.5, \"blackAndWhite\": true}");
        assert_eq!(
            (&*found.name, found.strength, found.black_and_white),
            ("Sera", 63, true)
        );
        for (strength, used) in [("-5", 0), ("900", 100), ("\"much\"", 100), ("null", 100)] {
            let found = details(&format!("{{\"strength\": {strength}}}"));
            assert_eq!(found.strength, used, "{strength}");
        }
        assert_eq!(details("[1]"), FilterDetails::default());
        let found = details(
            r#"{"effects": ["grain", "sparkles", 3], "recipe": {"exposure": 900, "tint": "x"}}"#,
        );
        assert!(found.effects.grain && !found.effects.bloom);
        let recipe = found.recipe.unwrap();
        assert_eq!((recipe.from, recipe.adjustments.exposure), (None, 100));
        assert_eq!(recipe.adjustments.tint, 0);
    }

    #[test]
    fn saves_new_filters_and_changes_their_details() {
        let folder = tempfile::tempdir().unwrap();
        let filters = FsFilters::new(folder.path().join("filters"));
        let details = FilterDetails {
            name: "Sera d'estate".to_owned(),
            description: "Warm".to_owned(),
            author: "Me".to_owned(),
            strength: 80,
            black_and_white: true,
            effects: Effects {
                grain: true,
                ..Effects::default()
            },
            recipe: Some(Recipe {
                from: Some("flashbackgold".to_owned()),
                adjustments: Adjustments {
                    exposure: -100,
                    tint: 7,
                    ..Adjustments::default()
                },
            }),
        };
        assert_eq!(filters.add("Gold", b"one", &details).unwrap(), "Gold");
        assert_eq!(filters.add("gold", b"two", &details).unwrap(), "gold 2");
        assert_eq!(filters.find("gold").unwrap(), None);
        let own = filters.own(&["gold"]).unwrap();
        assert_eq!(own.len(), 2);
        assert_eq!(own[1].details, details);
        assert_eq!(filters.read(&own[1].file).unwrap(), b"two");

        // What somebody else added stays.
        let file = own[1].details_file.clone().unwrap();
        fs::write(&file, r#"{"name":"Old","license":"CC0"}"#).unwrap();
        filters.describe(&own[1], &details).unwrap();
        assert!(fs::read_to_string(&file).unwrap().contains("CC0"));
        assert_eq!(filters.own(&["gold"]).unwrap()[1].details, details);

        // Editing it again changes the picture too, and leaves nothing behind.
        filters
            .replace(&own[1], b"three", &FilterDetails::default())
            .unwrap();
        let again = filters.own(&["gold"]).unwrap().remove(1);
        assert_eq!(filters.read(&again.file).unwrap(), b"three");
        assert_eq!(again.details.effects, Effects::default());
        assert_eq!(fs::read_dir(filters.folder()).unwrap().count(), 4);

        fs::remove_file(&own[0].file).unwrap();
        assert!(filters.describe(&own[0], &details).is_err());

        // A filter without details gets some.
        fs::write(folder.path().join("filters").join("Plain.lut.png"), "").unwrap();
        let plain = filters.own(&["gold"]).unwrap().pop().unwrap();
        filters.describe(&plain, &details).unwrap();
        let plain = filters.own(&["gold"]).unwrap().pop().unwrap();
        assert_eq!((&*plain.id, plain.details), ("Plain", details));
    }
}
