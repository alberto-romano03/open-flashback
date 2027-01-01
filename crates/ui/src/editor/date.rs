//! The fonts and the orders of the date.

use std::path::Path;
use std::rc::Rc;

use flashback_core::edit::words;
use flashback_core::pictures::{FontSample, Request, Shape, Source};
use flashback_core::ports::datetime::LocalDateTime;
use flashback_core::ports::edits::{DateFormat, DateStamp, DateStyle};
use slint::{ComponentHandle as _, ModelRc, SharedString, VecModel};

use super::{DATE, PhotoEditor, controls};
use crate::album::Marks;
use crate::rows::as_int;
use crate::{Editor, Texts};

/// The space for a few digits.
const ORDER_SAMPLE: (f32, f32) = (128.0, 24.0);
const FONT_SAMPLE: (f32, f32) = (72.0, 26.0);

impl PhotoEditor {
    pub(crate) fn set_fonts(self: &Rc<Self>, fonts: Vec<String>) {
        if self.desk.borrow().is_none() {
            return;
        }
        self.with(|window| {
            let own = window.global::<Texts>().invoke_own_digits();
            let names = fonts.iter().map(|file| font_name(file).into());
            let names: Vec<SharedString> = std::iter::once(own).chain(names).collect();
            let files = std::iter::once(SharedString::default());
            let files: Vec<_> = files.chain(fonts.iter().map(SharedString::from)).collect();
            let editor = window.global::<Editor>();
            editor.set_font_names(ModelRc::new(VecModel::from(names)));
            editor.set_font_files(ModelRc::new(VecModel::from(files)));
        });
        self.samples.reset(fonts.len() + 1);
        let all = std::iter::once("").chain(fonts.iter().map(String::as_str));
        for (index, font) in all.enumerate() {
            self.samples.set(
                index,
                Some(self.digits(font, "26 08", FONT_SAMPLE)),
                Marks::default(),
            );
        }
        self.fonts.replace(Some(fonts));
        self.show_digits();
    }

    /// The user added a font, to use it here.
    pub(crate) fn font_added(self: &Rc<Self>, font: String) {
        if self.desk.borrow().is_none() {
            return;
        }
        let name = font_name(&font);
        self.change(|sheet| sheet.draft.date.style.font = font);
        self.tell(|texts| texts.invoke_font_added(name.into()));
    }

    pub(super) fn digits(&self, font: &str, text: &str, space: (f32, f32)) -> Request {
        Request {
            source: Source::Font(FontSample {
                font: font.to_owned(),
                text: text.to_owned(),
            }),
            shape: Shape::Fit(self.pixels(space.0), self.pixels(space.1)),
        }
    }

    /// The font, and the date of the photo in all orders.
    pub(super) fn show_digits(&self) {
        if self.tab() != DATE {
            return;
        }
        let Some(DateStamp { style, .. }) = self
            .desk
            .borrow()
            .as_ref()
            .and_then(|desk| Some(desk.sheet()?.draft.date.clone()))
        else {
            return;
        };
        let taken = self
            .desk
            .borrow()
            .as_ref()
            .and_then(|desk| desk.sheet()?.taken.clone());
        // That of the sample photo.
        let taken = taken.or_else(|| LocalDateTime::parse("2026-08-12T12:00:00").ok());
        let Some(taken) = taken else { return };
        let texts = DateFormat::ALL.map(|format| {
            let style = DateStyle {
                format,
                ..style.clone()
            };
            words(&style, &taken).join(" ")
        });
        if self.orders.len() != texts.len() {
            self.orders.reset(texts.len());
        }
        for (index, text) in texts.iter().enumerate() {
            self.orders.set(
                index,
                Some(self.digits(&style.font, text, ORDER_SAMPLE)),
                Marks::default(),
            );
        }
        self.with(|window| {
            let editor = window.global::<Editor>();
            let texts = texts.iter().map(SharedString::from).collect();
            controls::renew(&editor.get_date_texts(), texts, |model| {
                editor.set_date_texts(model);
            });
            let fonts = self.fonts.borrow();
            let fonts = fonts.as_deref().unwrap_or_default();
            let place = fonts.iter().position(|font| *font == style.font);
            editor.set_font(if style.font.is_empty() {
                0
            } else {
                place.map_or(-1, |place| as_int(place + 1))
            });
        });
    }
}

/// The name of a font file as a person would write it.
pub(crate) fn font_name(file: &str) -> String {
    let stem = Path::new(file).file_stem().unwrap_or_default();
    stem.to_string_lossy().replace(['-', '_'], " ")
}
