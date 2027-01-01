//! Between a draft and the controls that show it.

use flashback_core::edit::{Draft, crop, turned_size};
use flashback_core::ports::edits::{Colour, Corner, Crop, CropShape, DateFormat, Part, Ratio};
use flashback_core::ports::filters::{Adjustments, Effects, FilterDetails, Recipe};
use slint::{Color, ComponentHandle as _, Model as _, ModelRc, VecModel};

use crate::rows::{as_int, update};
use crate::{AppWindow, Editor, Theme};

/// The order is that in `crop.slint`.
pub(super) const SHAPES: [CropShape; 9] = [
    CropShape::Original,
    CropShape::Free,
    CropShape::Ratio(Ratio(1, 1)),
    CropShape::Ratio(Ratio(5, 4)),
    CropShape::Ratio(Ratio(4, 3)),
    CropShape::Ratio(Ratio(7, 5)),
    CropShape::Ratio(Ratio(3, 2)),
    CropShape::Ratio(Ratio(16, 9)),
    CropShape::Ratio(Ratio(65, 24)),
];

pub(super) fn to_color(Colour([red, green, blue]): Colour) -> Color {
    Color::from_rgb_u8(red, green, blue)
}

pub(super) fn from_color(color: Color) -> Colour {
    Colour([color.red(), color.green(), color.blue()])
}

/// The place of a value in a list for the page.
fn place<T: PartialEq>(all: &[T], value: &T) -> i32 {
    all.iter()
        .position(|other| other == value)
        .map_or(-1, as_int)
}

fn chosen<T: Copy + Default>(all: &[T], place: i32) -> T {
    let place = usize::try_from(place).ok();
    place
        .and_then(|place| all.get(place))
        .copied()
        .unwrap_or_default()
}

/// Shows a draft. `photo` is the size of its photo.
pub(super) fn set(window: &AppWindow, draft: &Draft, photo: (u32, u32)) {
    let editor = window.global::<Editor>();
    set_look(&editor, &draft.look);
    set_crop(&editor, &draft.crop, photo);

    editor.set_frame_size(draft.border.size.into());
    editor.set_frame_bottom(draft.border.bottom.into());
    editor.set_frame_colour(to_color(draft.border.colour));

    let style = &draft.date.style;
    editor.set_date_on(draft.date.printed);
    editor.set_date_order(place(&DateFormat::ALL, &style.format));
    editor.set_date_size(style.size.into());
    editor.set_date_corner(place(&Corner::ALL, &style.corner));
    editor.set_date_on_frame(style.on_border);
    editor.set_date_colour_automatic(style.colour.is_none());
    let usual = window.global::<Theme>().get_date_orange();
    editor.set_date_colour(style.colour.map_or(usual, to_color));
}

pub(super) fn set_crop(editor: &Editor<'_>, new: &Crop, photo: (u32, u32)) {
    let share = |part: u32| (f64::from(part) / f64::from(Part::ONE)) as f32;
    let (width, height) = turned_size(new.turn, photo);
    editor.set_photo_width(width as f32);
    editor.set_photo_height(height as f32);
    editor.set_tilt(new.turn.tilt.into());
    editor.set_crop_shape(place(&SHAPES, &new.shape));
    editor.set_crop_stands(crop::is_tall(new, photo));
    editor.set_crop_turns(matches!(new.shape, CropShape::Ratio(Ratio(a, b)) if a != b));
    editor.set_crop_is_free(!matches!(new.shape, CropShape::Ratio(_)));
    editor.set_crop_is_cut(new.shape == CropShape::Free);
    editor.set_crop_left(share(new.part.left));
    editor.set_crop_top(share(new.part.top));
    editor.set_crop_width(share(new.part.width));
    editor.set_crop_height(share(new.part.height));
}

fn set_look(editor: &Editor<'_>, details: &FilterDetails) {
    let recipe = details.recipe.as_ref();
    let light = recipe.map(|recipe| recipe.adjustments).unwrap_or_default();
    let effects = details.effects;
    let amounts = |amounts: &[i8]| amounts.iter().copied().map(i32::from).collect();
    // The sliders stay, so that the keyboard does not lose its place.
    renew(
        &editor.get_light(),
        amounts(&[
            light.exposure,
            light.contrast,
            light.highlights,
            light.shadows,
            light.black_point,
        ]),
        |model| editor.set_light(model),
    );
    renew(
        &editor.get_colour(),
        amounts(&[light.saturation, light.temperature, light.tint]),
        |model| editor.set_colour(model),
    );
    renew(
        &editor.get_lens(),
        vec![effects.bloom, effects.aberration, effects.vignette],
        |model| editor.set_lens(model),
    );
    renew(
        &editor.get_film(),
        vec![effects.halation, effects.grain],
        |model| editor.set_film(model),
    );
    editor.set_strength(details.strength.into());
    editor.set_black_and_white(details.black_and_white);
}

/// Takes what the sliders and switches say. The rest stays as it is.
pub(super) fn read(editor: &Editor<'_>, draft: &mut Draft) {
    // The order is that in `state.slint`.
    let (light, colour) = (editor.get_light(), editor.get_colour());
    let light = |index| amount(light.row_data(index));
    let colour = |index| amount(colour.row_data(index));
    let (lens, film) = (editor.get_lens(), editor.get_film());
    let lens = |index| lens.row_data(index).unwrap_or_default();
    let film = |index| film.row_data(index).unwrap_or_default();
    let look = &mut draft.look;
    look.strength = percent(editor.get_strength());
    look.black_and_white = editor.get_black_and_white();
    look.effects = Effects {
        bloom: lens(0),
        aberration: lens(1),
        vignette: lens(2),
        halation: film(0),
        grain: film(1),
    };
    look.recipe = Some(Recipe {
        from: draft_start(look),
        adjustments: Adjustments {
            exposure: light(0),
            contrast: light(1),
            highlights: light(2),
            shadows: light(3),
            black_point: light(4),
            saturation: colour(0),
            temperature: colour(1),
            tint: colour(2),
        },
    });

    draft.border.size = percent(editor.get_frame_size());
    draft.border.bottom = percent(editor.get_frame_bottom());
    draft.border.colour = from_color(editor.get_frame_colour());

    draft.date.printed = editor.get_date_on();
    let style = &mut draft.date.style;
    style.size = editor.get_date_size().clamp(0, 1000) as u16;
    style.corner = chosen(&Corner::ALL, editor.get_date_corner());
    style.on_border = editor.get_date_on_frame();
    let automatic = editor.get_date_colour_automatic();
    style.colour = (!automatic).then(|| from_color(editor.get_date_colour()));
}

fn draft_start(look: &FilterDetails) -> Option<String> {
    look.recipe.as_ref()?.from.clone()
}

fn amount(value: Option<i32>) -> i8 {
    // Fits, because it is at most 100.
    value.unwrap_or_default().clamp(-100, 100) as i8
}

fn percent(value: i32) -> u8 {
    value.clamp(0, 100) as u8
}

pub(super) fn renew<T: Clone + 'static>(
    model: &ModelRc<T>,
    values: Vec<T>,
    set: impl FnOnce(ModelRc<T>),
) {
    match model.as_any().downcast_ref::<VecModel<T>>() {
        Some(model) => update(model, values),
        None => set(ModelRc::new(VecModel::from(values))),
    }
}
