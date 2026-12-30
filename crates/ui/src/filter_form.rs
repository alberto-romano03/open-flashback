//! The dialog that adds a filter or changes its details.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use flashback_core::app::{Command, FilterDraft};
use flashback_core::film::Trial;
use flashback_core::pictures::{Request, Shape, Source};
use flashback_core::ports::filters::FilterDetails;
use slint::{ComponentHandle as _, SharedString, Weak};

use crate::album::Album;
use crate::{AppWindow, DialogKind, Editor, FilterForm, Shell, Texts, Tile, TileState};

/// Side of the preview, as in `dialogs.slint`.
const PREVIEW: f32 = 112.0;

pub(crate) struct Form {
    window: Weak<AppWindow>,
    album: Rc<Album>,
    send: Box<dyn Fn(Command)>,
    draft: RefCell<Option<FilterDraft>>,
    /// The name that was suggested, so that it is not taken for the user's.
    suggested: RefCell<SharedString>,
    /// The key of the filter to remove.
    doomed: RefCell<Option<String>>,
    /// A preview is being made. The next one waits, because moving the slider
    /// asks for more than can be made.
    busy: Cell<bool>,
}

impl Form {
    pub(crate) fn connect(
        window: &AppWindow,
        album: Rc<Album>,
        send: impl Fn(Command) + 'static,
    ) -> Rc<Self> {
        let this = Rc::new(Self {
            window: window.as_weak(),
            album,
            send: Box::new(send),
            draft: RefCell::default(),
            suggested: RefCell::default(),
            doomed: RefCell::default(),
            busy: Cell::new(false),
        });
        let form = window.global::<FilterForm>();
        form.on_add(this.call(|this| {
            this.show(None);
            this.with(|window| window.global::<Shell>().set_dialog(DialogKind::EditFilter));
        }));
        form.on_choose_file(this.call(|this| {
            this.with(|window| {
                let title = window.global::<Texts>().invoke_choose_filter();
                (this.send)(Command::ChooseFilter(title.into()));
            });
        }));
        form.on_adjusted(this.call(Self::preview));
        form.on_save(this.call(|this| {
            if let Some(draft) = this.current() {
                (this.send)(Command::SaveFilter(draft));
            }
        }));
        form.on_remove(this.call(|this| {
            if let Some(key) = this.doomed.take() {
                (this.send)(Command::RemoveFilter(key));
            }
        }));
        this
    }

    fn call(self: &Rc<Self>, action: impl Fn(&Rc<Self>) + 'static) -> impl Fn() + 'static {
        let this = self.clone();
        move || action(&this)
    }

    fn with(&self, change: impl FnOnce(&AppWindow)) {
        if let Some(window) = self.window.upgrade() {
            change(&window);
        }
    }

    /// Asks before the filter goes.
    pub(crate) fn ask_to_remove(&self, key: String, label: &str) {
        self.doomed.replace(Some(key));
        self.with(|window| {
            window.global::<FilterForm>().set_doomed(label.into());
            window
                .global::<Shell>()
                .set_dialog(DialogKind::RemoveFilter);
        });
    }

    /// A filter was opened, to add it or to change it.
    pub(crate) fn open(self: &Rc<Self>, mut draft: FilterDraft) {
        self.with(|window| {
            let shell = window.global::<Shell>();
            let is_open = shell.get_dialog() == DialogKind::EditFilter;
            let is_wanted = if is_made_here(&draft) {
                window.global::<Editor>().get_open()
            } else {
                is_open || draft.film.is_some()
            };
            // The user closed the dialog or the editor before the answer came.
            if !is_wanted {
                return;
            }
            if draft.film.is_none() && !is_made_here(&draft) {
                // Another file for the same form.
                let form = window.global::<FilterForm>();
                let typed = form.get_filter_name();
                if !typed.is_empty() && typed != *self.suggested.borrow() {
                    draft.details.name = typed.into();
                }
                draft.details.description = form.get_description().into();
                draft.details.author = form.get_author().into();
                draft.details.strength = percent(form.get_strength());
                draft.details.black_and_white = form.get_black_and_white();
            }
            self.show(Some(draft));
            if !is_open {
                shell.set_dialog(DialogKind::EditFilter);
            }
        });
    }

    /// It was saved, or there is nothing to save any more.
    pub(crate) fn close(&self) {
        self.draft.take();
        self.with(|window| {
            let shell = window.global::<Shell>();
            if shell.get_dialog() == DialogKind::EditFilter {
                shell.set_dialog(DialogKind::None);
            }
        });
    }

    fn show(self: &Rc<Self>, draft: Option<FilterDraft>) {
        self.with(|window| {
            let form = window.global::<FilterForm>();
            let (file, editing, details) = match &draft {
                Some(draft) => (
                    draft.file_name.as_str(),
                    draft.film.is_some(),
                    draft.details.clone(),
                ),
                None => ("", false, FilterDetails::default()),
            };
            form.set_editing(editing);
            form.set_made_here(draft.as_ref().is_some_and(is_made_here));
            form.set_filter_name(details.name.as_str().into());
            form.set_description(details.description.into());
            form.set_author(details.author.into());
            form.set_strength(details.strength.into());
            form.set_black_and_white(details.black_and_white);
            form.set_preview(Tile {
                state: if draft.is_some() {
                    TileState::Loading
                } else {
                    TileState::Missing
                },
                ..Tile::default()
            });
            // Last, because then the dialog moves the focus.
            form.set_file(file.into());
            self.suggested.replace(details.name.into());
        });
        self.draft.replace(draft);
        self.busy.set(false);
        self.preview();
    }

    /// The draft with what the user typed.
    fn current(&self) -> Option<FilterDraft> {
        let window = self.window.upgrade()?;
        let form = window.global::<FilterForm>();
        let draft = self.draft.borrow().clone()?;
        Some(FilterDraft {
            details: FilterDetails {
                name: form.get_filter_name().into(),
                description: form.get_description().into(),
                author: form.get_author().into(),
                strength: percent(form.get_strength()),
                black_and_white: form.get_black_and_white(),
                ..draft.details
            },
            ..draft
        })
    }

    fn wanted(&self) -> Option<Trial> {
        let draft = self.current()?;
        Some(Trial::new(draft.picture, &draft.details))
    }

    fn preview(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let (Some(window), Some(trial)) = (self.window.upgrade(), self.wanted()) else {
            return;
        };
        let side = PREVIEW * window.window().scale_factor();
        let request = Request {
            source: Source::Trial(trial.clone()),
            shape: Shape::Square(side.round() as u32),
        };
        self.busy.set(true);
        let this = Rc::downgrade(self);
        let found = self.album.get(request, move |picture| {
            let Some(this) = this.upgrade() else { return };
            this.busy.set(false);
            // Another file may have been opened meanwhile.
            if this
                .wanted()
                .is_some_and(|wanted| wanted.is_same_file(&trial))
            {
                this.show_preview(picture);
            }
            if this.wanted().is_some_and(|wanted| wanted != trial) {
                this.preview();
            }
        });
        if found.is_some() {
            self.busy.set(false);
            self.show_preview(found);
        }
    }

    fn show_preview(&self, picture: Option<slint::Image>) {
        self.with(|window| {
            window.global::<FilterForm>().set_preview(Tile {
                state: if picture.is_some() {
                    TileState::Ready
                } else {
                    TileState::Missing
                },
                picture: picture.unwrap_or_default(),
                raw: false,
            });
        });
    }
}

/// Whether it comes from the editor and not from a file.
fn is_made_here(draft: &FilterDraft) -> bool {
    draft.file_name.is_empty()
}

fn percent(value: i32) -> u8 {
    // Fits, because it is at most 100.
    value.clamp(0, 100) as u8
}
