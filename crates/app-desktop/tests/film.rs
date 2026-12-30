//! Whole photos through the film rules of `core` and the real JPEG codec. Some
//! results are compared with the Flutter app (see `tests/golden/README.md`).

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

use std::fs;
use std::io::BufReader;
use std::path::PathBuf;

use flashback_adapters::fake::FakeFilters;
use flashback_adapters::filters_fs::FsFilters;
use flashback_adapters::jpeg::JpegCodec;
use flashback_core::film::{Film, Look};
use flashback_ports::image::ImageCodec as _;

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(name)
}

/// The decoded pixels of an upright photo.
fn pixels(jpeg: &[u8]) -> Vec<u8> {
    let mut pixels = Vec::new();
    JpegCodec
        .edit(jpeg, &mut |_, rgb| pixels.extend_from_slice(rgb))
        .unwrap();
    pixels
}

/// The pixels of a picture in `tests/golden`.
fn png_pixels(name: &str) -> Vec<u8> {
    let file = fs::File::open(golden(name)).unwrap();
    let mut reader = png::Decoder::new(BufReader::new(file)).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut pixels).unwrap();
    pixels
}

fn mean_difference(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / a.len() as f64
}

#[test]
fn developing_changes_only_the_colours() {
    let scene = fs::read(golden("scene1.jpg")).unwrap();
    for film in Film::ALL {
        let look = Look::load(&film, &FakeFilters).unwrap();
        let mut ideal = pixels(&scene);
        let before = ideal.clone();
        look.apply(&mut ideal);
        assert!(
            mean_difference(&before, &ideal) > 3.0,
            "{film:?} does nothing"
        );

        let edited = JpegCodec.edit(&scene, &mut |_, rgb| look.apply(rgb));
        let loss = mean_difference(&pixels(&edited.unwrap()), &ideal);
        assert!(loss < 3.0, "{film:?}: {loss}");
    }
}

/// The user's own filters and `tests/golden/local`, see the README there.
fn local_filters() -> FsFilters {
    FsFilters::new(golden("../../filters"))
}

/// The Flutter app does not have the sample.
fn original_films() -> impl Iterator<Item = Film> {
    let films = Film::ALL.into_iter();
    films.filter(|film| *film != Film::Sample)
}

#[test]
#[ignore = "needs the original filters and tests/golden/local"]
fn colours_match_the_flutter_app() {
    let input = png_pixels("colours.png");
    for film in original_films() {
        let mut ours = input.clone();
        Look::load(&film, &local_filters())
            .unwrap()
            .apply(&mut ours);
        let flutter = png_pixels(&format!("local/colours.{}.png", film.key()));
        assert_eq!(ours.len(), flutter.len());

        let differences = ours.iter().zip(&flutter).map(|(a, b)| a.abs_diff(*b));
        assert!(differences.clone().max().unwrap() <= 1, "{film:?}");
        let same = differences.filter(|difference| *difference == 0).count();
        assert!(
            same * 1000 >= ours.len() * 995,
            "{film:?}: {same} of {}",
            ours.len()
        );
    }
}

/// The two apps use different JPEG encoders, which round differently. So the
/// files are not equal, but ours must be just as close to the ideal result.
#[test]
#[ignore = "needs the original filters and tests/golden/local"]
fn developed_photos_are_as_good_as_those_of_the_flutter_app() {
    let scene = fs::read(golden("scene1.jpg")).unwrap();
    for film in original_films() {
        let look = Look::load(&film, &local_filters()).unwrap();
        let mut ideal = pixels(&scene);
        look.apply(&mut ideal);

        let ours = pixels(
            &JpegCodec
                .edit(&scene, &mut |_, rgb| look.apply(rgb))
                .unwrap(),
        );
        let flutter =
            pixels(&fs::read(golden(&format!("local/scene1.{}.jpg", film.key()))).unwrap());

        let (our_loss, flutter_loss) = (
            mean_difference(&ours, &ideal),
            mean_difference(&flutter, &ideal),
        );
        let apart = mean_difference(&ours, &flutter);
        println!("{film:?}: loss {our_loss:.3}, Flutter {flutter_loss:.3}, apart {apart:.3}");
        assert!(
            our_loss <= flutter_loss * 1.02,
            "{film:?}: {our_loss} > {flutter_loss}"
        );
        assert!(apart <= 0.5, "{film:?}: {apart}");
    }
}

#[test]
fn turned_photos_are_upright_like_in_the_flutter_app() {
    for name in ["scene3", "scene6"] {
        let jpeg = fs::read(golden(&format!("{name}.jpg"))).unwrap();
        let ours = pixels(&JpegCodec.edit(&jpeg, &mut |_, _| {}).unwrap());
        let flutter = png_pixels(&format!("{name}.decoded.png"));

        // Only the loss of saving once more; a wrong turn gives about 90.
        let apart = mean_difference(&ours, &flutter);
        assert!(apart < 3.0, "{name}: {apart}");
    }
}
