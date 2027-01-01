//! JPEG photos.
//!
//! An upright photo is decoded, edited and encoded a few rows at a time, so a
//! 12.8-megapixel photo never exists in memory as a whole.

mod exif;

use std::cell::RefCell;

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use flashback_ports::datetime::LocalDateTime;
use flashback_ports::image::{Area, EditRows, ImageCodec, ImageError, Picture, Sheet};

use jpeg_encoder::{ColorType, Encoder, ImageBuffer, JpegColorType, rgb_to_ycbcr};
use zune_core::bytestream::ZCursor;
use zune_core::options::{DecoderOptions, JpegScale};
use zune_jpeg::{JpegDecoder, ScanlineReadStatus};

use self::exif::Exif;

/// The same as in the Flutter app. From 90 up, colour has full resolution.
const QUALITY: u8 = 90;
/// Enough for the tallest group of rows a JPEG is made of.
const BAND_ROWS: usize = 32;

/// JPEG codec without any platform code.
#[derive(Debug, Default)]
pub struct JpegCodec;

impl ImageCodec for JpegCodec {
    fn compose(
        &self,
        jpeg: &[u8],
        instead: Option<&Picture>,
        sheet: &Sheet,
        edit_part: EditRows<'_>,
        edit_sheet: EditRows<'_>,
    ) -> Result<Vec<u8>, ImageError> {
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        decoder.decode_headers().map_err(decode_error)?;
        let stored = decoder
            .dimensions()
            .ok_or_else(|| ImageError::Decode("no size".to_owned()))?;
        let mut exif = decoder.exif().cloned().and_then(Exif::parse);
        let orientation = exif.as_ref().map_or(1, Exif::orientation);
        let size = match instead {
            Some(photo) => (photo.width as usize, photo.height as usize),
            None => upright_size(stored, orientation),
        };
        if !fits(sheet, size) {
            return Err(ImageError::Encode("a part outside the photo".to_owned()));
        }

        // Developed photos are bigger than the originals: finer colour, and a
        // higher quality.
        let mut output = Vec::with_capacity(jpeg.len() * 2);
        let mut encoder = Encoder::new(&mut output, QUALITY);
        if let Some(exif) = &mut exif {
            exif.describe_new_photo(sheet.size);
            // Metadata that does not fit is not worth losing the photo.
            if let Err(error) = encoder.add_exif_metadata(exif.as_bytes()) {
                tracing::warn!(%error, "leaving out the metadata of a photo");
            }
        }

        if let Some(photo) = instead {
            let mut bands = photo.rgb.chunks(size.0 * 3 * BAND_ROWS);
            let mut read = |band: &mut Vec<u8>| {
                let next = bands.next();
                let next = next.ok_or_else(|| ImageError::Decode("too short".to_owned()))?;
                band.clear();
                band.extend_from_slice(next);
                Ok(())
            };
            lay_out(encoder, size.0, sheet, &mut read, edit_part, edit_sheet)?;
        } else if orientation == 1 {
            let mut rows = decoder.scanline_output();
            let mut read = |band: &mut Vec<u8>| {
                band.resize(size.0 * 3 * BAND_ROWS, 0);
                match rows
                    .read_scanlines(band, size.0 * 3)
                    .map_err(decode_error)?
                {
                    ScanlineReadStatus::RowsProcessed { rows } if rows > 0 => {
                        band.truncate(rows * size.0 * 3);
                        Ok(())
                    }
                    _ => Err(ImageError::Decode("its end is missing".to_owned())),
                }
            };
            lay_out(encoder, size.0, sheet, &mut read, edit_part, edit_sheet)?;
        } else {
            let pixels = decoder.decode().map_err(decode_error)?;
            let mut whole = Some(upright(&pixels, stored, orientation).0);
            let mut read = |band: &mut Vec<u8>| {
                *band = whole
                    .take()
                    .ok_or_else(|| ImageError::Decode("too short".to_owned()))?;
                Ok(())
            };
            lay_out(encoder, size.0, sheet, &mut read, edit_part, edit_sheet)?;
        }
        Ok(output)
    }

    fn taken(&self, jpeg: &[u8]) -> Option<LocalDateTime> {
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        decoder.decode_headers().ok()?;
        Exif::parse(decoder.exif()?.clone())?.taken()
    }

    fn size(&self, jpeg: &[u8]) -> Result<(u32, u32), ImageError> {
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        decoder.decode_headers().map_err(decode_error)?;
        let (width, height) = decoder
            .dimensions()
            .ok_or_else(|| ImageError::Decode("no size".to_owned()))?;
        let orientation = decoder
            .exif()
            .cloned()
            .and_then(Exif::parse)
            .map_or(1, |exif| exif.orientation());
        // A JPEG side has at most 16 bits.
        let (width, height) = (width as u32, height as u32);
        Ok(if orientation >= 5 {
            (height, width)
        } else {
            (width, height)
        })
    }

    fn decode(&self, jpeg: &[u8], at_least: Option<(u32, u32)>) -> Result<Picture, ImageError> {
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        decoder.decode_headers().map_err(decode_error)?;
        let no_size = || ImageError::Decode("no size".to_owned());
        let (width, height) = decoder.dimensions().ok_or_else(no_size)?;
        let orientation = decoder
            .exif()
            .cloned()
            .and_then(Exif::parse)
            .map_or(1, |exif| exif.orientation());

        if let Some((mut least_width, mut least_height)) = at_least {
            if orientation >= 5 {
                std::mem::swap(&mut least_width, &mut least_height);
            }
            let fits = |divisor: usize| {
                width / divisor >= least_width as usize && height / divisor >= least_height as usize
            };
            let scale = [
                (8, JpegScale::Eighth),
                (4, JpegScale::Quarter),
                (2, JpegScale::Half),
            ]
            .into_iter()
            .find_map(|(divisor, scale)| fits(divisor).then_some(scale));
            if scale.is_some() {
                let options = DecoderOptions::default().jpeg_set_scale(scale);
                decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
            }
        }
        let mut rgb = decoder.decode().map_err(decode_error)?;
        let mut size = decoder.output_dimensions().ok_or_else(no_size)?;
        if rgb.len() != size.0 * size.1 * 3 {
            return Err(ImageError::Decode("unexpected size".to_owned()));
        }
        if orientation != 1 {
            (rgb, size) = upright(&rgb, size, orientation);
        }
        // A JPEG side has at most 16 bits.
        Ok(Picture {
            width: size.0 as u32,
            height: size.1 as u32,
            rgb,
        })
    }

    fn resize(
        &self,
        picture: &Picture,
        area: Area,
        (width, height): (u32, u32),
    ) -> Result<Picture, ImageError> {
        let source = ImageRef::new(picture.width, picture.height, &picture.rgb, PixelType::U8x3)
            .map_err(encode_error)?;
        let mut result = Image::new(width, height, PixelType::U8x3);
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom))
            .crop(area.left, area.top, area.width, area.height);
        Resizer::new()
            .resize(&source, &mut result, &options)
            .map_err(encode_error)?;
        Ok(Picture {
            width,
            height,
            rgb: result.into_vec(),
        })
    }

    fn encode(&self, picture: &Picture) -> Result<Vec<u8>, ImageError> {
        let side = |length: u32| u16::try_from(length).map_err(encode_error);
        let mut jpeg = Vec::new();
        Encoder::new(&mut jpeg, QUALITY)
            .encode(
                &picture.rgb,
                side(picture.width)?,
                side(picture.height)?,
                ColorType::Rgb,
            )
            .map_err(encode_error)?;
        Ok(jpeg)
    }
}

fn upright_size((width, height): (usize, usize), orientation: u16) -> (usize, usize) {
    if orientation >= 5 {
        (height, width)
    } else {
        (width, height)
    }
}

/// Whether the part is inside the photo and on the sheet.
fn fits(sheet: &Sheet, photo: (usize, usize)) -> bool {
    let inside = |start: u32, length: u32, all: usize| {
        length > 0 && u64::from(start) + u64::from(length) <= all as u64
    };
    let on = |start, length, all: u32| inside(start, length, all as usize);
    inside(sheet.from.0, sheet.part.0, photo.0)
        && inside(sheet.from.1, sheet.part.1, photo.1)
        && on(sheet.place.0, sheet.part.0, sheet.size.0)
        && on(sheet.place.1, sheet.part.1, sheet.size.1)
}

/// Encodes a sheet. `read` gives the rows of the whole photo.
fn lay_out(
    encoder: Encoder<&mut Vec<u8>>,
    photo_width: usize,
    sheet: &Sheet,
    read: ReadRows<'_>,
    edit_part: EditRows<'_>,
    edit_sheet: EditRows<'_>,
) -> Result<(), ImageError> {
    let pair = |(a, b): (u32, u32)| (a as usize, b as usize);
    let (size, from) = (pair(sheet.size), pair(sheet.from));
    let (part, place) = (pair(sheet.part), pair(sheet.place));
    let is_plain = part == size && part.0 == photo_width && from == (0, 0);
    let row_bytes = photo_width * 3;
    // The rows of the photo that were read last, and the number of the first.
    let (mut rows, mut first_row) = (Vec::new(), 0);
    let mut cut = Vec::new();
    let mut next = 0;
    let mut fill = |band: &mut Vec<u8>| {
        let first = next;
        if is_plain {
            read(band)?;
            // A group of rows may go on below the part.
            band.truncate((size.1 - first) * row_bytes);
            edit_part(first, band);
        } else {
            let count = BAND_ROWS.min(size.1 - first);
            band.clear();
            band.resize(count * size.0 * 3, 0);
            let (top, bottom) = (first.max(place.1), (first + count).min(place.1 + part.1));
            if top < bottom {
                cut.clear();
                for row in top..bottom {
                    let wanted = from.1 + row - place.1;
                    while wanted >= first_row + rows.len() / row_bytes {
                        first_row += rows.len() / row_bytes;
                        read(&mut rows)?;
                    }
                    let start = (wanted - first_row) * row_bytes + from.0 * 3;
                    cut.extend_from_slice(&rows[start..start + part.0 * 3]);
                }
                edit_part(top - place.1, &mut cut);
                let lines = band.chunks_exact_mut(size.0 * 3).skip(top - first);
                for (line, cut) in lines.zip(cut.chunks_exact(part.0 * 3)) {
                    line[place.0 * 3..][..cut.len()].copy_from_slice(cut);
                }
            }
        }
        edit_sheet(first, band);
        next += band.len() / (size.0 * 3);
        Ok(())
    };
    encode(encoder, size, &mut fill)
}

/// Replaces the band with the next rows of the photo, at least one.
type ReadRows<'a> = &'a mut dyn FnMut(&mut Vec<u8>) -> Result<(), ImageError>;

fn encode(
    encoder: Encoder<&mut Vec<u8>>,
    (width, height): (usize, usize),
    read: ReadRows<'_>,
) -> Result<(), ImageError> {
    let side = |length: usize| {
        u16::try_from(length).map_err(|_| ImageError::Encode("it is too large".to_owned()))
    };
    let photo = Photo {
        width: side(width)?,
        height: side(height)?,
        rows: RefCell::new(Rows {
            read,
            band: Vec::new(),
            first: 0,
            error: None,
        }),
    };
    encoder
        .encode_image(&photo)
        .map_err(|error| ImageError::Encode(error.to_string()))?;
    match photo.rows.into_inner().error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Hands rows to the encoder, which asks for them from top to bottom.
struct Photo<'a> {
    width: u16,
    height: u16,
    rows: RefCell<Rows<'a>>,
}

struct Rows<'a> {
    read: ReadRows<'a>,
    band: Vec<u8>,
    /// Number of the first row in `band`.
    first: usize,
    /// The encoder cannot be told about errors, so the first one waits here.
    error: Option<ImageError>,
}

impl ImageBuffer for &Photo<'_> {
    fn get_jpeg_color_type(&self) -> JpegColorType {
        JpegColorType::Ycbcr
    }

    fn width(&self) -> u16 {
        self.width
    }

    fn height(&self) -> u16 {
        self.height
    }

    fn fill_buffers(&self, y: u16, buffers: &mut [Vec<u8>; 4]) {
        let row_bytes = usize::from(self.width) * 3;
        let rows = &mut *self.rows.borrow_mut();
        let mut start = (usize::from(y) - rows.first) * row_bytes;
        if start == rows.band.len() && rows.error.is_none() {
            rows.first = usize::from(y);
            start = 0;
            rows.error = (rows.read)(&mut rows.band).err();
        }
        let [luma, blue, red, _] = buffers;
        if rows.error.is_some() {
            // The result will be thrown away, but the encoder needs a row.
            for buffer in [luma, blue, red] {
                buffer.resize(buffer.len() + usize::from(self.width), 0);
            }
            return;
        }
        for &[r, g, b] in rows.band[start..start + row_bytes].as_chunks::<3>().0 {
            let (y, cb, cr) = rgb_to_ycbcr(r, g, b);
            luma.push(y);
            blue.push(cb);
            red.push(cr);
        }
    }
}

/// Turns or mirrors a photo as its EXIF orientation (2 to 8) says.
fn upright(
    pixels: &[u8],
    (width, height): (usize, usize),
    orientation: u16,
) -> (Vec<u8>, (usize, usize)) {
    let (right, bottom) = (width - 1, height - 1);
    let size = upright_size((width, height), orientation);
    let pixels = pixels.as_chunks::<3>().0;
    let mut result = Vec::with_capacity(pixels.len() * 3);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let (from_x, from_y) = match orientation {
                2 => (right - x, y),
                3 => (right - x, bottom - y),
                4 => (x, bottom - y),
                5 => (y, x),
                6 => (y, bottom - x),
                7 => (right - y, bottom - x),
                8 => (right - y, x),
                _ => (x, y),
            };
            result.extend_from_slice(&pixels[from_y * width + from_x]);
        }
    }
    (result, size)
}

fn decode_error(error: impl std::fmt::Display) -> ImageError {
    ImageError::Decode(error.to_string())
}

fn encode_error(error: impl std::fmt::Display) -> ImageError {
    ImageError::Encode(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCENE: &[u8] = include_bytes!("../../../../tests/golden/scene1.jpg");
    const TURNED: &[u8] = include_bytes!("../../../../tests/golden/scene6.jpg");

    fn info(jpeg: &[u8]) -> ((usize, usize), Exif) {
        let mut decoder = JpegDecoder::new(ZCursor::new(jpeg));
        decoder.decode_headers().unwrap();
        (
            decoder.dimensions().unwrap(),
            Exif::parse(decoder.exif().unwrap().clone()).unwrap(),
        )
    }

    #[test]
    fn keeps_size_and_metadata() {
        let result = JpegCodec.edit(SCENE, &mut |_, _| {}).unwrap();
        let (size, exif) = info(&result);
        assert_eq!(size, (215, 149));
        let taken = b"2026:08:12 12:15:27";
        assert!(
            exif.as_bytes()
                .windows(taken.len())
                .any(|bytes| bytes == taken)
        );
    }

    #[test]
    fn knows_when_a_photo_was_taken() {
        let taken = JpegCodec.taken(SCENE).unwrap();
        assert_eq!(taken.as_str(), "2026-08-12T12:15:27.000");
    }

    #[test]
    fn a_turned_photo_becomes_upright_once() {
        let result = JpegCodec.edit(TURNED, &mut |_, _| {}).unwrap();
        let (size, exif) = info(&result);
        assert_eq!((size, exif.orientation()), ((149, 215), 1));
    }

    #[test]
    fn every_pixel_is_edited_once() {
        for jpeg in [SCENE, TURNED] {
            let mut bytes = 0;
            let width = JpegCodec.size(jpeg).unwrap().0 as usize;
            let mut count = |first, band: &mut [u8]| {
                assert_eq!(first * width * 3, bytes);
                bytes += band.len();
            };
            JpegCodec.edit(jpeg, &mut count).unwrap();
            assert_eq!(bytes, 215 * 149 * 3);
        }
    }

    #[test]
    fn a_part_lies_on_a_sheet_with_a_margin() {
        for jpeg in [SCENE, TURNED] {
            let mut photo = Vec::new();
            let whole = JpegCodec.size(jpeg).unwrap();
            let mut keep = |_, rows: &mut [u8]| photo.extend_from_slice(rows);
            JpegCodec.edit(jpeg, &mut keep).unwrap();
            for (from, part) in [((0, 0), whole), ((11, 40), (100, 90)), ((148, 0), (1, 149))] {
                let sheet = Sheet {
                    size: (part.0 + 9, part.1 + 50),
                    from,
                    part,
                    place: (4, 37),
                };
                let (mut cut, mut all) = (Vec::new(), Vec::new());
                let result = JpegCodec.compose(
                    jpeg,
                    None,
                    &sheet,
                    &mut |first, rows| {
                        assert_eq!(first * part.0 as usize * 3, cut.len());
                        cut.extend_from_slice(rows);
                        rows.fill(200);
                    },
                    &mut |first, rows| {
                        assert_eq!(first * sheet.size.0 as usize * 3, all.len());
                        all.extend_from_slice(rows);
                    },
                );
                let (size, _) = info(&result.unwrap());
                assert_eq!(size, (sheet.size.0 as usize, sheet.size.1 as usize));
                let pixel = |x: u32, y: u32| ((y * whole.0 + x) * 3) as usize;
                let expected: Vec<_> = (from.1..from.1 + part.1)
                    .flat_map(|y| &photo[pixel(from.0, y)..pixel(from.0 + part.0, y)])
                    .collect();
                assert!(cut.iter().collect::<Vec<_>>() == expected, "{from:?}");
                for (index, pixel) in all.chunks(3).enumerate() {
                    let index = index as u32;
                    let (x, y) = (index % sheet.size.0, index / sheet.size.0);
                    let on_part = (4..4 + part.0).contains(&x) && (37..37 + part.1).contains(&y);
                    assert_eq!(pixel, [if on_part { 200 } else { 0 }; 3], "{x} {y}");
                }
            }
        }
        let outside = Sheet {
            from: (1, 0),
            ..Sheet::whole((215, 149))
        };
        let result = JpegCodec.compose(SCENE, None, &outside, &mut |_, _| {}, &mut |_, _| {});
        assert!(matches!(result, Err(ImageError::Encode(_))));
    }

    #[test]
    fn other_pixels_get_the_metadata_of_the_photo() {
        let picture = Picture {
            width: 40,
            height: 90,
            rgb: (0..40 * 90 * 3).map(|byte| byte as u8).collect(),
        };
        let sheet = Sheet {
            size: (30, 50),
            from: (7, 35),
            part: (30, 50),
            place: (0, 0),
        };
        for jpeg in [SCENE, TURNED] {
            let mut part = Vec::new();
            let mut keep = |_, rows: &mut [u8]| part.extend_from_slice(rows);
            let result = JpegCodec.compose(jpeg, Some(&picture), &sheet, &mut keep, &mut |_, _| {});
            let (size, exif) = info(&result.unwrap());
            assert_eq!((size, exif.orientation()), ((30, 50), 1));
            assert_eq!(exif.taken(), info(jpeg).1.taken());
            assert_eq!(part[..90], picture.rgb[(35 * 40 + 7) * 3..][..90]);
            assert_eq!(part[49 * 90..], picture.rgb[(84 * 40 + 7) * 3..][..90]);
        }
    }

    #[test]
    fn small_versions_are_large_enough_and_upright() {
        let size = |jpeg, at_least| {
            let picture = JpegCodec.decode(jpeg, at_least).unwrap();
            assert_eq!(picture.rgb.len() as u32, picture.width * picture.height * 3);
            (picture.width, picture.height)
        };
        assert_eq!(JpegCodec.size(SCENE).unwrap(), (215, 149));
        assert_eq!(JpegCodec.size(TURNED).unwrap(), size(TURNED, None));
        assert_eq!(size(SCENE, None), (215, 149));
        assert_eq!(size(SCENE, Some((1000, 1000))), (215, 149));
        assert_eq!(size(SCENE, Some((100, 60))), (108, 75));
        assert_eq!(size(SCENE, Some((20, 10))), (27, 19));
        assert_eq!(size(TURNED, Some((60, 100))), (75, 108));
    }

    #[test]
    fn resizing_takes_only_the_chosen_area() {
        // Left half black, right half white.
        let rgb = (0..8)
            .flat_map(|i| [if i % 4 < 2 { 0 } else { 255 }; 3])
            .collect();
        let picture = Picture {
            width: 4,
            height: 2,
            rgb,
        };
        let right = Area {
            left: 2.0,
            top: 0.0,
            width: 2.0,
            height: 2.0,
        };
        let result = JpegCodec.resize(&picture, right, (3, 5)).unwrap();
        assert_eq!((result.width, result.height), (3, 5));
        assert!(
            result
                .rgb
                .chunks(9)
                .all(|row| row[3..].iter().all(|value| *value > 250))
        );
        let outside = Area { left: 3.0, ..right };
        assert!(JpegCodec.resize(&picture, outside, (3, 5)).is_err());

        let again = JpegCodec
            .decode(&JpegCodec.encode(&result).unwrap(), None)
            .unwrap();
        assert_eq!((again.width, again.height), (3, 5));
    }

    #[test]
    fn all_orientations() {
        // 1 2 3
        // 4 5 6
        let pixels: Vec<u8> = (1..=6).flat_map(|n| [n; 3]).collect();
        let turned = |orientation| {
            let (pixels, size) = upright(&pixels, (3, 2), orientation);
            assert_eq!(size, if orientation < 5 { (3, 2) } else { (2, 3) });
            pixels.iter().step_by(3).copied().collect::<Vec<_>>()
        };
        assert_eq!(turned(2), [3, 2, 1, 6, 5, 4]);
        assert_eq!(turned(3), [6, 5, 4, 3, 2, 1]);
        assert_eq!(turned(4), [4, 5, 6, 1, 2, 3]);
        assert_eq!(turned(5), [1, 4, 2, 5, 3, 6]);
        assert_eq!(turned(6), [4, 1, 5, 2, 6, 3]);
        assert_eq!(turned(7), [6, 3, 5, 2, 4, 1]);
        assert_eq!(turned(8), [3, 6, 2, 5, 1, 4]);
    }

    #[test]
    fn damaged_photos_are_errors() {
        for bad in [
            &b""[..],
            b"<html>",
            &SCENE[..100],
            &SCENE[..SCENE.len() / 2],
        ] {
            let result = JpegCodec.edit(bad, &mut |_, _| {});
            assert_eq!(JpegCodec.taken(&bad[..bad.len().min(100)]), None);
            assert!(
                matches!(result, Err(ImageError::Decode(_))),
                "{} bytes",
                bad.len()
            );
        }
    }
}
