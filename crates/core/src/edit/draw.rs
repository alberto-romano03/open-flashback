//! Draws a finished photo: in full size into a new file, or as small as the
//! screen needs it.

use std::thread;

use flashback_ports::datetime::LocalDateTime;
use flashback_ports::edits::Border;
use flashback_ports::image::{Area, ImageCodec, ImageError, Picture, Sheet};

use super::{Draft, Layout, turned, words};
use crate::film::{
    FONT_SIZE, Finish, Letters, Line, Look, MARGIN, PHOTO, Place, Stamp, View, needs_photo,
    needs_small, small_copy, small_copy_of_jpeg,
};

/// Like the light in old cameras, and what is used on photos without colours.
const ORANGE: [f32; 3] = [255.0, 76.5, 25.5];
const GREY: [f32; 3] = [204.0; 3];
/// How much of the height of a frame a date may take.
const ON_BORDER: f32 = 0.62;

/// Everything that is needed to finish a photo, apart from the photo.
#[derive(Clone, Copy)]
pub struct Drawing<'a> {
    pub codec: &'a dyn ImageCodec,
    pub draft: &'a Draft,
    pub look: &'a Look,
    /// The font for the date.
    pub letters: &'a Letters,
}

/// A photo in any size, already turned as the draft says, see [`turned`].
#[derive(Clone, Copy)]
pub struct Photo<'a> {
    pub picture: &'a Picture,
    /// Its full size as it came from the camera.
    pub size: (u32, u32),
    /// For the effects that ask for it, see [`needs_small`].
    pub small: Option<&'a Picture>,
    /// Any number that belongs to the photo.
    pub seed: usize,
    pub taken: &'a LocalDateTime,
}

/// A part of the finished photo in its full pixels: left, top, width, height.
type Window = [f64; 4];

/// A layout in another size, of which only a window is seen.
#[derive(Clone, Copy)]
struct Scene {
    layout: Layout,
    scale: f32,
    /// Left and upper edge of the window, in pixels of the result.
    from: (f32, f32),
    picture: (usize, usize),
}

impl Drawing<'_> {
    /// Writes the finished photo as a JPEG. `otherwise` is the date of a photo
    /// that does not tell when it was taken.
    pub fn finish(&self, jpeg: &[u8], otherwise: &LocalDateTime) -> Result<Vec<u8>, ImageError> {
        let Self { codec, look, .. } = *self;
        let size = codec.size(jpeg)?;
        let layout = Layout::new(size, &self.draft.crop, &self.draft.border);
        let sheet = layout.sheet;

        let turn = self.draft.crop.turn;
        // Turning needs all rows at once.
        let is_turned = !turn.is_none();
        let whole = (is_turned || needs_photo(look.effects())).then(|| codec.decode(jpeg, None));
        let mut whole = whole.transpose()?;
        if is_turned {
            whole = whole.map(|whole| turned(&whole, turn));
        }
        let small = needs_small(look.effects()).then(|| match &whole {
            Some(whole) if is_turned => small_copy(codec, whole),
            _ => small_copy_of_jpeg(codec, jpeg),
        });
        let small = small.transpose()?;
        let finish = Finish::new(
            look,
            view(&layout),
            whole.as_ref().map(|whole| (whole, (0.0, 0.0))),
            small.as_ref(),
            jpeg.len(),
        );
        let scene = Scene {
            layout,
            scale: 1.0,
            from: (0.0, 0.0),
            picture: (sheet.size.0 as usize, sheet.size.1 as usize),
        };
        let taken = self.draft.date.printed.then(|| codec.taken(jpeg)).flatten();
        let stamp = self.stamp(&scene, taken.as_ref().unwrap_or(otherwise));
        codec.compose(
            jpeg,
            whole.as_ref().filter(|_| is_turned),
            &sheet,
            &mut |first_row, rgb| finish.develop(look, first_row, rgb),
            &mut |first_row, rgb| {
                paint_border(&sheet, &self.draft.border, first_row, rgb);
                if let Some(stamp) = &stamp {
                    stamp.apply(first_row, rgb);
                }
            },
        )
    }

    pub fn layout(&self, photo: (u32, u32)) -> Layout {
        Layout::new(photo, &self.draft.crop, &self.draft.border)
    }

    /// The finished photo, as large as it can be within this space.
    pub fn preview(&self, photo: &Photo<'_>, space: (u32, u32)) -> Result<Picture, ImageError> {
        let (width, height) = self.layout(photo.size).sheet.size;
        let pixels = crate::pictures::fitting((width, height), space);
        let window = [0.0, 0.0, f64::from(width), f64::from(height)];
        self.draw(photo, window, pixels)
    }

    /// The date with what is around it, in exactly this size. `None` without
    /// a date.
    pub fn close_up(
        &self,
        photo: &Photo<'_>,
        pixels: (u32, u32),
    ) -> Result<Option<Picture>, ImageError> {
        let scene = Scene {
            layout: self.layout(photo.size),
            scale: 1.0,
            from: (0.0, 0.0),
            picture: (0, 0),
        };
        let Some((line, place)) = self.line(&scene, photo.taken) else {
            return Ok(None);
        };
        let (width, height) = (f64::from(pixels.0), f64::from(pixels.1));
        let sheet = scene.layout.sheet.size;
        let (sheet_width, sheet_height) = (f64::from(sheet.0), f64::from(sheet.1));
        let text = (f64::from(line.width), f64::from(line.height()));
        let scale = (width * 0.62 / text.0.max(1.0))
            .min(height * 0.5 / text.1.max(1.0))
            .max(width / sheet_width)
            .max(height / sheet_height);
        let (wide, high) = (width / scale, height / scale);
        let left = f64::from(place.x) - if place.starts { 0.0 } else { text.0 };
        let window = [
            (left + (text.0 - wide) / 2.0).clamp(0.0, (sheet_width - wide).max(0.0)),
            (f64::from(place.y) - (text.1 + high) / 2.0).clamp(0.0, (sheet_height - high).max(0.0)),
            wide,
            high,
        ];
        self.draw(photo, window, pixels).map(Some)
    }

    fn draw(
        &self,
        photo: &Photo<'_>,
        window: Window,
        pixels: (u32, u32),
    ) -> Result<Picture, ImageError> {
        let (width, height) = (pixels.0.max(1), pixels.1.max(1));
        let layout = self.layout(photo.size);
        let Sheet {
            from, part, place, ..
        } = layout.sheet;
        let [left, top, wide, high] = window;
        // Almost the same in both directions, apart from rounding.
        let (across, down) = (f64::from(width) / wide, f64::from(height) / high);

        // What is seen of the photo, in pixels of the result.
        let seen = |place: u32, length: u32, start: f64, scale: f64, room: u32| {
            let side = |at: u32| (f64::from(at) - start) * scale;
            let first = side(place).round().clamp(0.0, f64::from(room)) as u32;
            let last = side(place + length).round().clamp(0.0, f64::from(room)) as u32;
            (first, last - first)
        };
        let (x, part_width) = seen(place.0, part.0, left, across, width);
        let (y, part_height) = seen(place.1, part.1, top, down, height);

        let Border { colour, .. } = self.draft.border;
        let count = width as usize * height as usize;
        let mut result = Picture {
            width,
            height,
            rgb: colour.0.repeat(count),
        };
        if part_width > 0 && part_height > 0 {
            // The same rectangle in pixels of the whole photo in full size.
            let start = (
                f64::from(x) / across + left - f64::from(place.0) + f64::from(from.0),
                f64::from(y) / down + top - f64::from(place.1) + f64::from(from.1),
            );
            let size = (
                f64::from(part_width) / across,
                f64::from(part_height) / down,
            );
            let cut = self.cut(
                photo.picture,
                layout.photo,
                start,
                size,
                (part_width, part_height),
            )?;
            let scaled = |(a, b): (f64, f64)| ((a * across) as f32, (b * down) as f32);
            let whole = |(a, b): (u32, u32)| scaled((f64::from(a), f64::from(b)));
            let (kept_from, kept) = (whole(from), whole(part));
            let view = View {
                photo: whole(layout.photo),
                from: scaled(start),
                width: part_width as usize,
                kept: [kept_from.0, kept_from.1, kept.0, kept.1],
            };
            let developed = develop_part(self.look, view, &cut, photo.small, photo.seed);
            let row = part_width as usize * 3;
            let lines = result.rgb.chunks_exact_mut(width as usize * 3);
            for (line, part) in lines.skip(y as usize).zip(developed.chunks_exact(row)) {
                line[x as usize * 3..][..row].copy_from_slice(part);
            }
        }
        let scene = Scene {
            layout,
            scale: across as f32,
            from: ((left * across) as f32, (top * across) as f32),
            picture: (width as usize, height as usize),
        };
        if let Some(stamp) = self.stamp(&scene, photo.taken) {
            stamp.apply(0, &mut result.rgb);
        }
        Ok(result)
    }

    /// Cuts out a rectangle that is given in pixels of the full size.
    fn cut(
        &self,
        picture: &Picture,
        full: (u32, u32),
        start: (f64, f64),
        size: (f64, f64),
        pixels: (u32, u32),
    ) -> Result<Picture, ImageError> {
        let side = |start: f64, length: f64, full: u32, there: u32| {
            let (there, share) = (f64::from(there), f64::from(there) / f64::from(full.max(1)));
            let length = (length * share).min(there);
            ((start * share).clamp(0.0, there - length), length)
        };
        let (left, width) = side(start.0, size.0, full.0, picture.width);
        let (top, height) = side(start.1, size.1, full.1, picture.height);
        if pixels == (picture.width, picture.height) && left + top < 0.5 {
            return Ok(picture.clone());
        }
        let area = Area {
            left,
            top,
            width,
            height,
        };
        self.codec.resize(picture, area, pixels)
    }

    fn stamp(&self, scene: &Scene, date: &LocalDateTime) -> Option<Stamp> {
        let (line, place) = self.line(scene, date)?;
        Some(line.print(&place))
    }

    /// The date and its place, if it is printed.
    fn line(&self, scene: &Scene, date: &LocalDateTime) -> Option<(Line<'_>, Place)> {
        if !self.draft.date.printed {
            return None;
        }
        let style = &self.draft.date.style;
        let Scene {
            layout,
            scale,
            from,
            picture,
        } = *scene;
        let Sheet { part, place, .. } = layout.sheet;
        let size = f32::from(style.size) / 100.0;
        let usual = part.0.max(part.1) as f32 * scale / PHOTO;
        let (left, right) = (
            place.0 as f32 * scale - from.0,
            (place.0 + part.0) as f32 * scale - from.0,
        );
        let (top, bottom) = (
            place.1 as f32 * scale - from.1,
            (place.1 + part.1) as f32 * scale - from.1,
        );
        let colour = match style.colour {
            Some(colour) => colour.0.map(f32::from),
            None if self.look.is_colourless() => GREY,
            None => ORANGE,
        };
        let on_border = style.on_border && self.draft.border.is_there();
        let (letters, x, y) = if on_border {
            let (middle, height) = if style.corner.is_top() {
                let height = layout.side as f32 * scale;
                (top - height / 2.0, height)
            } else {
                let height = layout.bottom as f32 * scale;
                (bottom + height / 2.0, height)
            };
            let letters = (usual * size).min(height * ON_BORDER / FONT_SIZE);
            let x = if style.corner.is_left() { left } else { right };
            (letters, x, middle + letters * FONT_SIZE / 2.0)
        } else {
            let letters = usual * size;
            let x = if style.corner.is_left() {
                left + MARGIN.0 * usual
            } else {
                right - MARGIN.0 * usual
            };
            let y = if style.corner.is_top() {
                top + MARGIN.1 * usual + FONT_SIZE * letters
            } else {
                bottom - MARGIN.1 * usual
            };
            (letters, x, y)
        };
        let line = self.letters.line(&words(style, date), letters);
        let place = Place {
            picture,
            x,
            starts: style.corner.is_left(),
            y,
            soft: !on_border,
            colour,
        };
        Some((line, place))
    }
}

/// A part in full size.
fn view(layout: &Layout) -> View {
    let pair = |(a, b): (u32, u32)| (a as f32, b as f32);
    let (from, part) = (pair(layout.sheet.from), pair(layout.sheet.part));
    View {
        photo: pair(layout.photo),
        from,
        width: layout.sheet.part.0 as usize,
        kept: [from.0, from.1, part.0, part.1],
    }
}

/// Fills what is around the photo in a group of rows.
fn paint_border(sheet: &Sheet, border: &Border, first_row: usize, rgb: &mut [u8]) {
    if sheet.size == sheet.part {
        return;
    }
    let colour = border.colour.0;
    let (left, top) = (sheet.place.0 as usize, sheet.place.1 as usize);
    let (right, bottom) = (left + sheet.part.0 as usize, top + sheet.part.1 as usize);
    let fill = |pixels: &mut [u8]| pixels.as_chunks_mut::<3>().0.fill(colour);
    let rows = rgb.chunks_exact_mut(sheet.size.0 as usize * 3);
    for (row, pixels) in (first_row..).zip(rows) {
        if (top..bottom).contains(&row) {
            fill(&mut pixels[..left * 3]);
            fill(&mut pixels[right * 3..]);
        } else {
            fill(pixels);
        }
    }
}

/// Develops a part of a photo in memory, on several cores.
pub(crate) fn develop_part(
    look: &Look,
    view: View,
    part: &Picture,
    small: Option<&Picture>,
    seed: usize,
) -> Vec<u8> {
    /// Less than this is done before a thread has started.
    const FEWEST_ROWS: usize = 64;
    let mut rgb = part.rgb.clone();
    let row = part.width as usize * 3;
    if row == 0 {
        return rgb;
    }
    let finish = Finish::new(look, view, Some((part, view.from)), small, seed);
    let workers = thread::available_parallelism().map_or(1, |cores| cores.get() / 2);
    let rows = (part.height as usize)
        .div_ceil(workers.max(1))
        .max(FEWEST_ROWS);
    thread::scope(|scope| {
        let mut groups = rgb.chunks_mut(rows * row).enumerate();
        // This thread takes the first one.
        let first = groups.next();
        for (group, rgb) in groups {
            let finish = &finish;
            scope.spawn(move || finish.develop(look, group * rows, rgb));
        }
        if let Some((_, rgb)) = first {
            finish.develop(look, 0, rgb);
        }
    });
    rgb
}
