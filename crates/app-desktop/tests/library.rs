//! The library rules of `core` together with the real file-system store.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

use std::fs;
use std::path::PathBuf;

use flashback_adapters::library_fs::FsRollStore;
use flashback_core::library::{
    new_roll, older_roll_id, record_download, rename, roll_id, sort_newest_first,
};
use flashback_core::protocol::http::{CameraInfo, RollParams};
use flashback_core::protocol::media::{MediaKind, RemoteFile, local_name};
use flashback_ports::datetime::LocalDateTime;
use flashback_ports::library::{RollFolder, RollId, RollStore as _};

fn at(text: &str) -> LocalDateTime {
    LocalDateTime::parse(text).unwrap()
}

fn jpg(name: &str) -> RemoteFile {
    RemoteFile {
        kind: MediaKind::Jpg,
        name: name.to_owned(),
        size: None,
    }
}

#[test]
fn two_transfers_on_one_day_share_a_roll() {
    let temp = tempfile::tempdir().unwrap();
    let store = FsRollStore::new(temp.path().to_owned());
    let camera = CameraInfo::parse(br#"{"serialNumber":"123456789"}"#).unwrap();

    for (time, photo) in [
        ("2026-08-12T09:00:00", "1.JPG"),
        ("2026-08-12T18:00:00", "2.JPG"),
    ] {
        let id = roll_id(&camera.serial_number, &at(time)).unwrap();
        let mut roll = match store.load(&id).unwrap() {
            Some(roll) => roll,
            None => {
                let mut roll = new_roll(&camera, &RollParams::default(), at(time));
                rename(&mut roll, "Beach");
                roll
            }
        };
        record_download(&mut roll, &jpg(photo), true);
        store.save(&id, &roll).unwrap();
    }

    let rolls = store.list().unwrap().rolls;
    assert_eq!(rolls.len(), 1);
    assert_eq!(rolls[0].1.name.as_deref(), Some("Beach"));
    assert_eq!(rolls[0].1.created_at, at("2026-08-12T09:00:00"));
    let photos: Vec<_> = rolls[0].1.frames.iter().map(|f| &f.jpg_name[..]).collect();
    assert_eq!(photos, ["1.JPG", "2.JPG"]);
}

/// Checks a copy of a real library, and changes only its `roll.json` files:
/// `FLASHBACK_LIBRARY_COPY=<folder> cargo test -p app-desktop -- --ignored`
#[test]
#[ignore = "needs a copy of a real library"]
fn a_copy_of_a_real_library_survives() {
    let root = PathBuf::from(std::env::var_os("FLASHBACK_LIBRARY_COPY").unwrap());
    let store = FsRollStore::new(root.clone());
    let mut listing = store.list().unwrap();
    assert!(listing.unreadable.is_empty(), "{:?}", listing.unreadable);
    assert!(!listing.rolls.is_empty(), "no rolls found");
    sort_newest_first(&mut listing.rolls);

    for (id, roll) in &listing.rolls {
        let names = [roll_id, older_roll_id].map(|name| name(&roll.serial, &roll.created_at));
        assert!(names.iter().flatten().any(|name| name == id), "{id}");
        let index = root.join(id.as_str()).join("roll.json");
        let before = fs::read(&index).unwrap();
        store.save(id, roll).unwrap();
        assert!(
            before == fs::read(&index).unwrap(),
            "{id}: roll.json changed"
        );
        assert_eq!(store.load(id).unwrap().as_ref(), Some(roll));

        for path in roll
            .frames
            .iter()
            .flat_map(|frame| frame.developed.values())
        {
            let found = store.find_developed(id, path).unwrap();
            assert!(
                found.starts_with(&root),
                "{id}: used a photo outside the copy"
            );
        }
        for frame in &roll.frames {
            if frame.dng_downloaded {
                let size = frame.dng_size.and_then(|size| u64::try_from(size).ok());
                let name = frame.dng_name.clone();
                check_photo(
                    &store,
                    id,
                    RemoteFile {
                        kind: MediaKind::Raw,
                        name,
                        size,
                    },
                );
            }
            if frame.jpg_downloaded {
                check_photo(&store, id, jpg(&frame.jpg_name));
            }
        }
        println!("{id}: {} photos, unchanged", roll.frames.len());
    }
}

/// Photos that the Flutter app downloaded must pass the stricter check.
fn check_photo(store: &FsRollStore, id: &RollId, file: RemoteFile) {
    let folder = match file.kind {
        MediaKind::Raw => RollFolder::Raw,
        MediaKind::Jpg => RollFolder::Jpg,
    };
    let path = store
        .file_path(id, folder, &local_name(&file.name).unwrap())
        .unwrap();
    let bytes = fs::read(path).unwrap();
    file.verify(bytes.len() as u64, &bytes[..4], &bytes[bytes.len() - 4..])
        .unwrap();
}
