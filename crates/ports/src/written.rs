//! How a look, a crop, a frame and a date are written down as JSON: in the
//! file next to a filter, and for a single photo in `roll.json`.
//!
//! People write such files too, so every value that makes no sense is left out.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::edits::{
    Border, Colour, Corner, Crop, CropShape, DateFormat, DateStamp, DateStyle, Edits, Part, Ratio,
    Turn,
};
use crate::filters::{Adjustments, Effects, FilterDetails, Recipe};

/// The font that comes with the app.
const OWN_DIGITS: &str = "digital";
const FORMATS: [&str; 4] = ["yy mm", "yy mm dd", "dd mm yy", "mm dd yy"];
const CORNERS: [&str; 4] = ["tl", "tr", "bl", "br"];

/// Reads the details of a filter.
pub fn read_details(values: &Map<String, Value>) -> FilterDetails {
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
        crop: values
            .get("crop")
            .and_then(|crop| crop.get("ratio")?.as_str())
            .and_then(Ratio::parse),
        border: values
            .get("frame")
            .and_then(read_border)
            .filter(Border::is_there),
        date: values.get("date").and_then(read_date),
        recipe: values
            .get("recipe")
            .and_then(Value::as_object)
            .map(read_recipe),
    }
}

/// Writes the details of a filter and keeps what else is there.
pub fn write_details(details: &FilterDetails, values: &mut Map<String, Value>) {
    for (name, text) in [
        ("name", &details.name),
        ("description", &details.description),
        ("author", &details.author),
    ] {
        values.insert(name.to_owned(), text.as_str().into());
    }
    write_look(details, values);
    // Most filters have none of these.
    let crop = details
        .crop
        .map(|ratio| json!({ "ratio": ratio.to_string() }));
    put(values, "crop", crop);
    put(values, "frame", details.border.as_ref().map(border));
    put(values, "date", details.date.as_ref().map(date));
}

fn write_look(details: &FilterDetails, values: &mut Map<String, Value>) {
    values.insert("strength".to_owned(), details.strength.into());
    values.insert("blackAndWhite".to_owned(), details.black_and_white.into());
    let names: Vec<_> = effects(&mut details.effects.clone())
        .into_iter()
        .filter(|(_, on)| **on)
        .map(|(name, _)| Value::from(name))
        .collect();
    put(values, "effects", (!names.is_empty()).then(|| names.into()));
    if let Some(made) = &details.recipe {
        values.insert("recipe".to_owned(), recipe(made));
    }
}

fn put(values: &mut Map<String, Value>, name: &str, value: Option<Value>) {
    match value {
        Some(value) => values.insert(name.to_owned(), value),
        // The others keep their order.
        None => values.shift_remove(name),
    };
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

fn number(value: &Value, name: &str) -> Option<f64> {
    value.get(name)?.as_f64().map(f64::round)
}

fn read_border(value: &Value) -> Option<Border> {
    value.as_object()?;
    // `as` keeps the value between 0 and 255.
    let share = |name, most: u8| (number(value, name).unwrap_or_default() as u8).min(most);
    Some(Border {
        size: share("size", Border::LARGEST),
        bottom: share("bottom", Border::LARGEST_BOTTOM),
        colour: value
            .get("colour")
            .and_then(Value::as_str)
            .and_then(Colour::parse)
            .unwrap_or(Colour::WHITE),
    })
}

fn border(border: &Border) -> Value {
    json!({
        "size": border.size,
        "bottom": border.bottom,
        "colour": border.colour.to_string(),
    })
}

fn read_date(value: &Value) -> Option<DateStyle> {
    value.as_object()?;
    let text = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default();
    let place = |names: [&str; 4], name| names.iter().position(|known| *known == text(name));
    let font = text("font").trim();
    Some(DateStyle {
        format: place(FORMATS, "format").map_or_else(DateFormat::default, |n| DateFormat::ALL[n]),
        font: if font.eq_ignore_ascii_case(OWN_DIGITS) {
            String::new()
        } else {
            font.to_owned()
        },
        colour: Colour::parse(text("colour")),
        size: number(value, "size").map_or(100, |size| {
            (size as u16).clamp(DateStyle::SMALLEST, DateStyle::LARGEST)
        }),
        corner: place(CORNERS, "corner").map_or_else(Corner::default, |n| Corner::ALL[n]),
        on_border: value.get("onFrame") == Some(&Value::Bool(true)),
    })
}

fn date(style: &DateStyle) -> Value {
    let colour = style.colour.map(|colour| colour.to_string());
    json!({
        "format": FORMATS[style.format as usize],
        "font": if style.font.is_empty() { OWN_DIGITS } else { &style.font },
        "colour": colour.as_deref().unwrap_or("auto"),
        "size": style.size,
        "corner": CORNERS[style.corner as usize],
        "onFrame": style.on_border,
    })
}

fn read_crop(value: &Value) -> Option<Crop> {
    let quarters = number(value, "turn").unwrap_or_default() / 90.0;
    let tilt = value.get("tilt").and_then(Value::as_f64);
    let most = Turn::MOST_TILT;
    let turn = Turn {
        // `as` makes anything odd a small number.
        quarters: if (1.0..=3.0).contains(&quarters) {
            quarters as u8
        } else {
            0
        },
        tilt: ((tilt.unwrap_or_default() * 10.0).round() as i16).clamp(-most, most),
    };
    let shape = match value.get("ratio")?.as_str()? {
        "original" if turn.tilt == 0 => {
            return Some(Crop {
                turn,
                ..Crop::default()
            });
        }
        "original" => CropShape::Original,
        "free" => CropShape::Free,
        ratio => CropShape::Ratio(Ratio::parse(ratio)?),
    };
    let side = |name| {
        let share = value.get(name)?.as_f64()?;
        // `as` makes a number below 0 a 0.
        Some((share * f64::from(Part::ONE)).round() as u32)
    };
    let part = Part {
        left: side("left")?,
        top: side("top")?,
        width: side("width")?,
        height: side("height")?,
    };
    let fits = |start: u32, length: u32| {
        length > 0
            && start
                .checked_add(length)
                .is_some_and(|end| end <= Part::ONE)
    };
    (fits(part.left, part.width) && fits(part.top, part.height)).then(|| Crop {
        shape,
        tall: value.get("portrait").and_then(Value::as_bool),
        part,
        turn,
    })
}

fn crop(crop: &Crop) -> Value {
    let ratio = match crop.shape {
        CropShape::Original => "original".to_owned(),
        CropShape::Free => "free".to_owned(),
        CropShape::Ratio(ratio) => ratio.to_string(),
    };
    let share = |millionths: u32| f64::from(millionths) / f64::from(Part::ONE);
    let mut value = json!({ "ratio": ratio });
    // A tilted photo loses its corners, whatever its shape.
    if crop.shape != CropShape::Original || crop.turn.tilt != 0 {
        value["left"] = share(crop.part.left).into();
        value["top"] = share(crop.part.top).into();
        value["width"] = share(crop.part.width).into();
        value["height"] = share(crop.part.height).into();
    }
    if crop.turn.quarters > 0 {
        value["turn"] = (u16::from(crop.turn.quarters) * 90).into();
    }
    if crop.turn.tilt != 0 {
        value["tilt"] = (f64::from(crop.turn.tilt) / 10.0).into();
    }
    if let Some(tall) = crop.tall {
        value["portrait"] = tall.into();
    }
    value
}

impl Serialize for Edits {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut values = Map::new();
        if let Some(look) = &self.look {
            let mut written = Map::new();
            write_look(look, &mut written);
            values.insert("look".to_owned(), written.into());
        }
        put(&mut values, "crop", self.crop.as_ref().map(crop));
        put(&mut values, "frame", self.border.as_ref().map(border));
        let stamp = self.date.as_ref().map(|stamp| {
            let mut value = date(&stamp.style);
            value["printed"] = stamp.printed.into();
            value
        });
        put(&mut values, "date", stamp);
        values.serialize(serializer)
    }
}

/// Never fails because of an odd value: a photo without edits is better than a
/// roll that cannot be read.
impl<'de> Deserialize<'de> for Edits {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let look = value.get("look").and_then(Value::as_object);
        Ok(Self {
            look: look.map(read_details).map(FilterDetails::only_look),
            crop: value.get("crop").and_then(read_crop),
            border: value.get("frame").and_then(read_border),
            date: value.get("date").and_then(|value| {
                Some(DateStamp {
                    style: read_date(value)?,
                    printed: value.get("printed") == Some(&Value::Bool(true)),
                })
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edits() -> Edits {
        Edits {
            look: Some(FilterDetails {
                strength: 70,
                effects: Effects {
                    grain: true,
                    ..Effects::default()
                },
                recipe: Some(Recipe {
                    from: Some("flashbackgold".to_owned()),
                    adjustments: Adjustments {
                        exposure: -12,
                        ..Adjustments::default()
                    },
                }),
                ..FilterDetails::default()
            }),
            crop: Some(Crop {
                shape: CropShape::Ratio(Ratio(3, 2)),
                tall: Some(false),
                part: Part {
                    left: 123_457,
                    top: 1,
                    width: 700_001,
                    height: 626_213,
                },
                turn: Turn {
                    quarters: 3,
                    tilt: -123,
                },
            }),
            border: Some(Border {
                size: 6,
                bottom: 16,
                colour: Colour([243, 234, 217]),
            }),
            date: Some(DateStamp {
                printed: true,
                style: DateStyle {
                    format: DateFormat::DayMonthYear,
                    font: "Type writer.ttf".to_owned(),
                    colour: Some(Colour([255, 77, 26])),
                    size: 150,
                    corner: Corner::TopLeft,
                    on_border: true,
                },
            }),
        }
    }

    #[test]
    fn edits_come_back_unchanged() {
        let all = edits();
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Edits>(&text).unwrap(), all, "{text}");
        // To take away what the film of the roll brings.
        let nothing = Edits {
            crop: Some(Crop::default()),
            border: Some(Border::default()),
            date: Some(DateStamp::default()),
            ..Edits::default()
        };
        let text = serde_json::to_string(&nothing).unwrap();
        assert_eq!(serde_json::from_str::<Edits>(&text).unwrap(), nothing);
        assert_eq!(serde_json::to_string(&Edits::default()).unwrap(), "{}");
    }

    #[test]
    fn whole_photos_can_be_turned() {
        for (quarters, tilt) in [(0, 0), (1, 0), (2, 450), (0, -1)] {
            let crop = Crop {
                turn: Turn { quarters, tilt },
                ..Crop::default()
            };
            assert_eq!(read_crop(&self::crop(&crop)), Some(crop));
        }
        let odd = json!({ "ratio": "original", "turn": 45, "tilt": "much" });
        assert_eq!(read_crop(&odd), Some(Crop::default()));
        let far = json!({ "ratio": "1:1", "left": 0, "top": 0, "width": 1, "height": 1,
            "turn": 1e9, "tilt": -1e9 });
        let turn = read_crop(&far).unwrap().turn;
        assert_eq!((turn.quarters, turn.tilt), (0, -Turn::MOST_TILT));
    }

    #[test]
    fn odd_edits_are_left_out() {
        for odd in [
            "null",
            "3",
            r#"{"look":3,"crop":"3:2","frame":[],"date":true}"#,
            r#"{"crop":{"ratio":"3:2"}}"#,
            r#"{"crop":{"ratio":"free","left":0.5,"top":0,"width":0.6,"height":1}}"#,
            r#"{"crop":{"ratio":"free","left":0.5,"top":0,"width":0,"height":1}}"#,
            r#"{"crop":{"ratio":"free","left":1e300,"top":0,"width":1e300,"height":1}}"#,
        ] {
            let edits: Edits = serde_json::from_str(odd).unwrap();
            assert_eq!(edits, Edits::default(), "{odd}");
        }
    }

    #[test]
    fn filters_can_have_a_crop_a_frame_and_a_date() {
        let read = |text: &str| read_details(&serde_json::from_str(text).unwrap());
        let found = read(
            r##"{"crop":{"ratio":"3:2"},"frame":{"size":99,"colour":"#F3EAD9"},
                "date":{"format":"dd mm yy","font":"Digital","colour":"auto","size":9,"corner":"tr"}}"##,
        );
        assert_eq!(found.crop, Some(Ratio(3, 2)));
        let border = found.border.unwrap();
        assert_eq!((border.size, border.bottom), (30, 0));
        assert_eq!(border.colour, Colour([243, 234, 217]));
        let date = found.date.unwrap();
        assert_eq!((&*date.font, date.size), ("", 50));
        assert_eq!(date.format, DateFormat::DayMonthYear);
        assert_eq!((date.corner, date.colour), (Corner::TopRight, None));

        let none = read(r#"{"crop":{"ratio":"free"},"frame":{"size":0},"date":false}"#);
        assert_eq!(none, FilterDetails::default());

        let mut values = Map::new();
        values.insert("license".to_owned(), "CC0".into());
        write_details(&found_again(), &mut values);
        assert_eq!(read_details(&values), found_again());
        write_details(&FilterDetails::default(), &mut values);
        let names: Vec<_> = values.keys().map(String::as_str).collect();
        let expected = [
            "license",
            "name",
            "description",
            "author",
            "strength",
            "blackAndWhite",
        ];
        assert_eq!(names, expected);
    }

    fn found_again() -> FilterDetails {
        let Edits { border, date, .. } = edits();
        FilterDetails {
            crop: Some(Ratio(16, 9)),
            border,
            date: date.map(|date| date.style),
            ..FilterDetails::default()
        }
    }
}
