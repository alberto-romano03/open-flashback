//! What happens when the user presses or moves something on the page.

use std::rc::Rc;
use std::time::Duration;

use flashback_core::app::Command;
use flashback_core::edit::crop::{self, Handle};
use flashback_core::ports::edits::{Colour, DateFormat};
use flashback_core::ports::filters::FilterDetails;
use slint::{Color, ComponentHandle as _, TimerMode};

use super::{CROP, FRAME, LOOK, PhotoEditor, controls};
use crate::rows::as_int;
use crate::{Editor, Texts};

impl PhotoEditor {
    pub(super) fn connect_page(self: &Rc<Self>, editor: &Editor<'_>) {
        editor.on_create(self.call(|this| {
            this.open_filter(None, None, None, FilterDetails::default());
            this.choose_photo();
        }));
        editor.on_resized({
            let this = self.clone();
            move |width, height| {
                let area = (this.pixels(width), this.pixels(height));
                if this.area.replace(area) != area {
                    // A new page finds its size in a few steps.
                    let weak = Rc::downgrade(&this);
                    let once = TimerMode::SingleShot;
                    this.settle.start(once, Duration::ZERO, move || {
                        if let Some(this) = weak.upgrade() {
                            this.show();
                        }
                    });
                }
            }
        });
        editor.on_close_up_resized({
            let this = self.clone();
            move |width, height| {
                this.close_up.set((this.pixels(width), this.pixels(height)));
                this.show();
            }
        });
        editor.on_pick_tab({
            let this = self.clone();
            move |tab| this.open_tab(tab)
        });
        editor.on_show_photo({
            let this = self.clone();
            move |index| this.show_photo(index)
        });
        editor.on_leave(self.call(Self::leave));
        editor.on_close(self.call(Self::close));
        editor.on_save(self.call(Self::save));
        editor.on_export(self.call(Self::export));
        editor.on_save_as_filter(self.call(Self::make_filter));
    }

    pub(super) fn connect_parts(self: &Rc<Self>, editor: &Editor<'_>) {
        editor.on_adjusted(self.call(|this| {
            this.with(|window| {
                let editor = window.global::<Editor>();
                this.on_sheet(|sheet| controls::read(&editor, &mut sheet.draft));
            });
            this.changed();
        }));
        editor.on_reset(self.call(Self::reset));
        editor.on_pick_start({
            let this = self.clone();
            move |index| this.pick_start(index)
        });
        editor.on_pick_shape({
            let this = self.clone();
            move |index| {
                let shape = usize::try_from(index).ok();
                if let Some(shape) = shape.and_then(|index| controls::SHAPES.get(index)) {
                    this.reshape(|crop, photo| crop::shaped(crop, *shape, crop.tall, photo));
                }
            }
        });
        editor.on_turn_crop({
            let this = self.clone();
            move |tall| {
                this.reshape(|crop, photo| crop::shaped(crop, crop.shape, Some(tall), photo));
            }
        });
        editor.on_turn_photo(self.call(|this| {
            // The crop does not belong to the picture that is still there.
            this.with(|window| window.global::<Editor>().set_whole(false));
            this.set_crop(false, |crop, _| crop::turned(crop));
        }));
        editor.on_tilt_photo({
            let this = self.clone();
            move |tenths| {
                let tenths = i16::try_from(tenths).unwrap_or_default();
                if let Some(desk) = this.desk.borrow_mut().as_mut() {
                    desk.tilt(tenths);
                }
                this.show_crop(false);
            }
        });
        editor.on_hold_crop(self.call(|this| {
            if let Some(desk) = this.desk.borrow_mut().as_mut()
                && let Some(sheet) = desk.sheet()
            {
                desk.held = sheet.draft.crop;
            }
        }));
        editor.on_pull_crop({
            let this = self.clone();
            move |x, y, right, down| {
                let held = this.desk.borrow().as_ref().map(|desk| desk.held);
                let Some(held) = held else { return };
                let (right, down) = (right.into(), down.into());
                let handle = Handle {
                    x: x.signum() as i8,
                    y: y.signum() as i8,
                };
                this.set_crop(false, |_, photo| {
                    if (x, y) == (0, 0) {
                        crop::moved(&held, right, down, photo)
                    } else {
                        crop::pulled(&held, handle, right, down, photo)
                    }
                });
            }
        });
        editor.on_nudge_crop({
            let this = self.clone();
            move |right, down| {
                this.set_crop(false, |crop, photo| {
                    crop::moved(crop, right.into(), down.into(), photo)
                });
            }
        });
        editor.on_pick_date_order({
            let this = self.clone();
            move |index| {
                let order = usize::try_from(index).ok();
                if let Some(order) = order.and_then(|index| DateFormat::ALL.get(index)) {
                    this.change(|sheet| sheet.draft.date.style.format = *order);
                }
            }
        });
        editor.on_pick_font({
            let this = self.clone();
            move |index| {
                let fonts = this.fonts.borrow();
                let fonts = fonts.as_deref().unwrap_or_default();
                // The first one is that of the app.
                let font = usize::try_from(index - 1).ok();
                let font = font.and_then(|index| fonts.get(index));
                let font = font.cloned().unwrap_or_default();
                this.change(|sheet| sheet.draft.date.style.font = font);
            }
        });
        editor.on_add_font(self.call(|this| {
            this.with(|window| {
                let title = window.global::<Texts>().invoke_choose_font().into();
                (this.links.send)(Command::ChooseFont(title));
            });
        }));
        editor.on_colour_text(|colour| {
            let text = controls::from_color(colour).to_string();
            text.to_uppercase().into()
        });
        editor.on_read_colour(|text| {
            let text = text.trim().trim_start_matches('#');
            let colour = Colour::parse(&format!("#{text}"));
            colour.map_or(Color::default(), controls::to_color)
        });
    }

    pub(super) fn connect_pasting(self: &Rc<Self>, editor: &Editor<'_>) {
        editor.on_copy_edits(self.call(|this| {
            if let Some(desk) = this.desk.borrow_mut().as_mut() {
                desk.copy();
            }
            this.show_pasting();
            this.show();
        }));
        editor.on_paste_resized({
            let this = self.clone();
            move |side| {
                // While the panel opens, it is not wide enough for anything.
                if side > 0.0 && this.paste_side.replace(side) != side {
                    this.show_pasting();
                }
            }
        });
        editor.on_stop_pasting(self.call(Self::stop_pasting));
        editor.on_paste_part({
            let this = self.clone();
            move |index| {
                if let Some(desk) = this.desk.borrow_mut().as_mut()
                    && let Some(clip) = &mut desk.clip
                {
                    let parts = &mut clip.parts;
                    let part = match index {
                        LOOK => &mut parts.look,
                        CROP => &mut parts.crop,
                        FRAME => &mut parts.border,
                        _ => &mut parts.date,
                    };
                    *part = !*part;
                }
                this.show_pasting();
            }
        });
        editor.on_paste_pick({
            let this = self.clone();
            move |index| {
                if let Some(desk) = this.desk.borrow_mut().as_mut()
                    && let Ok(index) = usize::try_from(index)
                    && let Some(photo) = desk.others().get(index)
                    && let Some(picked) = desk.picked.as_mut().and_then(|all| all.get_mut(*photo))
                {
                    *picked = !*picked;
                }
                this.show_pasting();
            }
        });
        editor.on_paste_pick_all(self.call(|this| {
            if let Some(desk) = this.desk.borrow_mut().as_mut() {
                let others = desk.others();
                let all = (0..desk.sheets.len()).map(|index| others.contains(&index));
                desk.picked = Some(all.collect());
            }
            this.show_pasting();
        }));
        editor.on_paste(self.call(|this| {
            let photos: Vec<_> = match this.desk.borrow().as_ref() {
                Some(desk) => desk
                    .others()
                    .into_iter()
                    .filter(|photo| desk.is_picked(*photo))
                    .collect(),
                None => return,
            };
            this.paste_onto(&photos);
            this.stop_pasting();
            for photo in &photos {
                this.show_in_strip(*photo);
            }
            this.tell(|texts| texts.invoke_pasted(as_int(photos.len())));
        }));
        editor.on_paste_here(self.call(|this| {
            let current = this.desk.borrow().as_ref().map(|desk| desk.current);
            this.paste_onto(current.as_slice());
            this.sync();
            this.tell(|texts| texts.invoke_edits_pasted());
        }));
    }

    pub(super) fn connect_chooser(self: &Rc<Self>, editor: &Editor<'_>) {
        editor.on_choose_photo(self.call(Self::choose_photo));
        editor.on_chooser_resized({
            let this = self.clone();
            move |width| this.layout_photos(width)
        });
        editor.on_pick_photo({
            let this = self.clone();
            move |roll, index| this.pick_photo(roll, index)
        });
    }
}
