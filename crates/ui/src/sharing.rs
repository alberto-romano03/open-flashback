//! Choosing photos of the open roll and handing them to other apps.

use std::cell::RefCell;
use std::rc::Rc;

use flashback_core::app::Photo;
use slint::{ComponentHandle as _, Model as _, VecModel, Weak};

use crate::rows::as_int;
use crate::{AppWindow, Roll};

pub(crate) struct Sharing {
    window: Weak<AppWindow>,
    /// One for every photo of the roll.
    picked: Rc<VecModel<bool>>,
    /// Which photos have a file.
    there: RefCell<Vec<bool>>,
}

impl Sharing {
    /// `share` gets the places of the chosen photos, and whether to zip them.
    pub(crate) fn connect(
        window: &AppWindow,
        share: impl Fn(Vec<usize>, bool) + 'static,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            window: window.as_weak(),
            picked: Rc::default(),
            there: RefCell::default(),
        });
        let roll = window.global::<Roll>();
        roll.set_picked(this.picked.clone().into());
        roll.on_start_sharing({
            let this = this.clone();
            move || {
                this.pick_all(true);
                this.set_open(true);
            }
        });
        roll.on_stop_sharing({
            let this = this.clone();
            move || this.set_open(false)
        });
        roll.on_pick_all({
            let this = this.clone();
            move |wanted| this.pick_all(wanted)
        });
        roll.on_pick({
            let this = this.clone();
            move |index| this.pick(usize::try_from(index).unwrap_or(usize::MAX))
        });
        roll.on_share({
            let this = this.clone();
            move || {
                let picked: Vec<_> = this
                    .picked
                    .iter()
                    .enumerate()
                    .filter_map(|(index, picked)| picked.then_some(index))
                    .collect();
                if let Some(window) = this.window.upgrade()
                    && !picked.is_empty()
                {
                    share(picked, window.global::<Roll>().get_zip());
                }
            }
        });
        this
    }

    /// Another roll was opened, or the same one with new files.
    pub(crate) fn set_photos(&self, photos: &[Photo]) {
        let there: Vec<_> = photos.iter().map(|photo| photo.path.is_some()).collect();
        if let Some(window) = self.window.upgrade() {
            let count = there.iter().filter(|there| **there).count();
            window.global::<Roll>().set_shareable(as_int(count));
        }
        self.there.replace(there);
        self.set_open(false);
        self.pick_all(false);
    }

    pub(crate) fn set_open(&self, open: bool) {
        if let Some(window) = self.window.upgrade() {
            window.global::<Roll>().set_sharing(open);
        }
    }

    fn pick_all(&self, wanted: bool) {
        let there = self.there.borrow();
        self.picked.set_vec(
            there
                .iter()
                .map(|there| *there && wanted)
                .collect::<Vec<_>>(),
        );
        self.count();
    }

    fn pick(&self, index: usize) {
        if self.there.borrow().get(index) == Some(&true)
            && let Some(picked) = self.picked.row_data(index)
        {
            self.picked.set_row_data(index, !picked);
            self.count();
        }
    }

    fn count(&self) {
        if let Some(window) = self.window.upgrade() {
            let count = self.picked.iter().filter(|picked| *picked).count();
            window.global::<Roll>().set_picked_count(as_int(count));
        }
    }
}
