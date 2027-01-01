//! Develops every JPG of a folder with every film in `filters`, prints the date on it, and
//! tells how long it took:
//! `cargo run --release -p app-desktop --example develop -- <photos> <output> [workers]`

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::jpeg::JpegCodec;
use flashback_core::edit::{Draft, Drawing};
use flashback_core::film::{Film, Letters, Look};
use flashback_ports::datetime::LocalDateTime;
use flashback_ports::image::ImageCodec as _;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        return Err("usage: develop <photos> <output> [workers]".into());
    };
    let workers: usize = args
        .next()
        .map_or(Ok(1), |count| count.to_string_lossy().parse())?;
    fs::create_dir_all(&output)?;

    let mut photos = Vec::new();
    for entry in fs::read_dir(input)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("jpg"))
        {
            photos.push(path);
        }
    }
    photos.sort();
    let letters = Letters::digital()?;
    let otherwise = LocalDateTime::parse("2026-01-01T12:00:00")?;
    let filters = FsFilters::new("filters".into());

    for film in Film::ALL {
        let start = Instant::now();
        let look = Look::load(&film, &filters)?;
        let ready = start.elapsed();
        let next = AtomicUsize::new(0);
        let develop = || -> Result<(), String> {
            while let Some(photo) = photos.get(next.fetch_add(1, Ordering::Relaxed)) {
                let jpeg = fs::read(photo).map_err(|error| error.to_string())?;
                let size = JpegCodec.size(&jpeg).map_err(|error| error.to_string())?;
                let drawing = Drawing {
                    codec: &JpegCodec,
                    draft: &Draft::of_film(Some(&film), size, true),
                    look: &look,
                    letters: &letters,
                };
                let developed = drawing
                    .finish(&jpeg, &otherwise)
                    .map_err(|error| error.to_string())?;
                let stem = photo.file_stem().unwrap_or_default().to_string_lossy();
                fs::write(output.join(format!("{stem}.{}.jpg", film.key())), developed)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        };
        thread::scope(|scope| {
            let workers: Vec<_> = (0..workers).map(|_| scope.spawn(develop)).collect();
            workers.into_iter().try_for_each(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Err("a worker crashed".to_owned()))
            })
        })?;
        let total = start.elapsed();
        println!(
            "{:<10} {} photos in {total:.0?}, {:.0?} each, film ready after {ready:.1?}",
            film.label(),
            photos.len(),
            total / u32::try_from(photos.len())?.max(1),
        );
    }
    Ok(())
}
