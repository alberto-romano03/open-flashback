//! Gives other photos what was done to one of them.

use std::rc::Rc;

use slint::ComponentHandle as _;

use super::{PhotoEditor, controls};
use crate::Editor;
use crate::rows::as_int;

impl PhotoEditor {
    pub(super) fn paste_onto(&self, photos: &[usize]) {
        let mut desk = self.desk.borrow_mut();
        let Some(desk) = desk.as_mut() else { return };
        for photo in photos {
            if let Some(draft) = desk.pasted(*photo)
                && let Some(sheet) = desk.sheets.get_mut(*photo)
            {
                sheet.draft = draft;
            }
        }
    }

    pub(super) fn stop_pasting(self: &Rc<Self>) {
        if let Some(desk) = self.desk.borrow_mut().as_mut() {
            desk.picked = None;
        }
        self.with(|window| window.global::<Editor>().set_pasting(false));
        self.paste.reset(0);
        self.offer_pasting();
        self.sync();
    }

    /// Something was copied from another photo.
    pub(super) fn offer_pasting(&self) {
        let desk = self.desk.borrow();
        let Some(desk) = desk.as_ref() else { return };
        let from = desk.clip.as_ref().map(|clip| clip.from);
        self.with(|window| {
            let can_paste = from.is_some_and(|from| from != desk.current);
            window.global::<Editor>().set_can_paste(can_paste);
        });
    }

    /// The photos to paste onto. The chosen ones look like they will.
    pub(super) fn show_pasting(&self) {
        let desk = self.desk.borrow();
        let Some(desk) = desk.as_ref() else { return };
        let Some(clip) = desk.clip.as_ref().filter(|_| desk.picked.is_some()) else {
            return;
        };
        let others = desk.others();
        self.with(|window| {
            let editor = window.global::<Editor>();
            let parts = clip.parts;
            let parts = vec![parts.look, parts.crop, parts.border, parts.date];
            controls::renew(&editor.get_paste_parts(), parts, |model| {
                editor.set_paste_parts(model);
            });
            let picked: Vec<_> = others.iter().map(|photo| desk.is_picked(*photo)).collect();
            editor.set_paste_count(as_int(picked.iter().filter(|picked| **picked).count()));
            controls::renew(&editor.get_paste_picked(), picked, |model| {
                editor.set_paste_picked(model);
            });
            let numbers = others.iter().map(|photo| as_int(photo + 1)).collect();
            controls::renew(&editor.get_paste_numbers(), numbers, |model| {
                editor.set_paste_numbers(model);
            });
            editor.set_comparing(false);
            editor.set_pasting(true);
        });
        if self.paste.len() != others.len() {
            self.paste.reset(others.len());
        }
        let side = self.paste_side.get();
        if side <= 0.0 {
            return;
        }
        for (index, photo) in others.iter().enumerate() {
            let Some(sheet) = desk.sheets.get(*photo) else {
                continue;
            };
            let pasted = desk
                .is_picked(*photo)
                .then(|| desk.pasted(*photo))
                .flatten();
            let draft = pasted.unwrap_or_else(|| sheet.draft.clone());
            let draft = if draft == sheet.saved {
                draft
            } else {
                desk.settled(&draft)
            };
            let (request, marks) = self.small(sheet, &draft, side);
            self.paste.set(index, request, marks);
        }
    }
}
