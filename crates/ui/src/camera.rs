//! The Camera page, the transfer of a roll and the key.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use flashback_core::app::{Command, Nearby, TransferOutcome};
use flashback_core::discovery::Camera as NearbyCamera;
use flashback_core::messages::Problem;
use flashback_core::ports::camera::{BluetoothError, DeviceId};
use flashback_core::protocol::advert::Model;
use flashback_core::protocol::gatt::WifiMode;
use flashback_core::self_timer;
use flashback_core::token::OwnerToken;
use flashback_core::transfer::{
    self, ACCESS_POINT_NAME, ACCESS_POINT_PASSWORD, Order, Phase, Report, Update,
};
use slint::{ComponentHandle, Model as _, ModelRc, SharedString, VecModel, Weak, format};

use crate::rows::{as_int, update};
use crate::scene::{Act, Palette, Scene};
use crate::self_timer::SelfTimerPage;
use crate::texts;
use crate::{
    AppWindow, Camera, CameraCard, CameraSearch, DialogKind, InfoField, Owner, Shell, Texts, Theme,
    Unload, UnloadStep, Wanted,
};

/// The app knows the looks of the variants 0 to 7 of the ONE35 V2.
const LAST_VARIANT: u16 = 7;
/// The ONE75 with black plates. All others have silver ones.
const BLACK_ONE75: u16 = 1;
const LAB: i32 = 1;

pub(crate) struct CameraPages {
    window: Weak<AppWindow>,
    send: Rc<dyn Fn(Command)>,
    self_timer: Rc<SelfTimerPage>,
    cameras: Rc<VecModel<CameraCard>>,
    /// The same cameras, as the engine described them.
    found: RefCell<Vec<NearbyCamera>>,
    /// The camera of the open transfer page.
    chosen: RefCell<Option<DeviceId>>,
    /// The key with which this app owns cameras.
    key: RefCell<Option<OwnerToken>>,
    /// Names of the saved networks.
    saved: Rc<VecModel<SharedString>>,
    scene: RefCell<Scene>,
    phase: Cell<Phase>,
    transferring: Cell<bool>,
}

impl CameraPages {
    pub(crate) fn connect(window: &AppWindow, send: impl Fn(Command) + 'static) -> Rc<Self> {
        let send: Rc<dyn Fn(Command)> = Rc::new(send);
        let pages = Rc::new(Self {
            window: window.as_weak(),
            self_timer: SelfTimerPage::connect(window, send.clone()),
            send,
            cameras: Rc::default(),
            found: RefCell::default(),
            chosen: RefCell::default(),
            key: RefCell::default(),
            saved: Rc::default(),
            scene: RefCell::default(),
            phase: Cell::default(),
            transferring: Cell::new(false),
        });
        let camera = window.global::<Camera>();
        camera.set_cameras(ModelRc::from(pages.cameras.clone()));
        camera.on_look(pages.call(|this, looking| (this.send)(Command::LookForCameras(looking))));
        camera.on_retry({
            let this = pages.clone();
            move || (this.send)(Command::LookForCameras(true))
        });
        camera.on_unload(pages.call(|this, index: i32| this.open(index)));
        camera.on_self_timer(pages.call(|this, index: i32| {
            if let Some((device, _)) = this.camera(index) {
                this.self_timer.open(device, &this.found.borrow());
            }
        }));

        window
            .global::<Shell>()
            .set_app_version(env!("CARGO_PKG_VERSION").into());
        let owner = window.global::<Owner>();
        owner.on_read_key({
            let this = pages.clone();
            move || {
                let key = this.key.borrow();
                key.as_ref()
                    .map(OwnerToken::to_text)
                    .unwrap_or_default()
                    .into()
            }
        });
        owner.on_use_key({
            let this = pages.clone();
            move |text| this.use_key(&text)
        });
        owner.on_new_key(pages.simple(|this| (this.send)(Command::NewKey)));

        let unload = window.global::<Unload>();
        unload.set_saved(ModelRc::from(pages.saved.clone()));
        unload.on_forget(pages.call(|this, index: i32| {
            if let Some(name) = this.saved_name(index) {
                (this.send)(Command::ForgetNetwork(name.into()));
            }
        }));
        unload.on_draw({
            let this = pages.clone();
            move |width, height| this.draw(width, height)
        });
        unload.on_close(pages.simple(Self::close));
        unload.on_choose(pages.call(|this, own| this.choose(own)));
        unload.on_choose_again(pages.simple(|this| this.go_to(UnloadStep::Choose)));
        unload.on_start(pages.simple(Self::start));
        unload.on_try_again(pages.simple(|this| this.go_to(UnloadStep::Form)));
        unload.on_cancel(pages.simple(|this| {
            (this.send)(Command::CancelTransfer);
            this.with(|window| window.global::<Unload>().set_cancelling(true));
        }));
        unload.on_go_to_lab(pages.simple(|this| {
            this.close();
            this.with(|window| window.set_current_section(LAB));
        }));
        pages
    }

    fn simple(self: &Rc<Self>, action: impl Fn(&Self) + 'static) -> impl Fn() + 'static {
        let this = self.clone();
        move || action(&this)
    }

    fn call<T>(self: &Rc<Self>, action: impl Fn(&Self, T) + 'static) -> impl Fn(T) + 'static {
        let this = self.clone();
        move |value| action(&this, value)
    }

    fn with(&self, change: impl FnOnce(&AppWindow)) {
        if let Some(window) = self.window.upgrade() {
            change(&window);
        }
    }

    pub(crate) fn show_nearby(&self, nearby: Nearby) {
        let found = match nearby {
            Nearby::Looking(found) => {
                self.with(|window| {
                    window.global::<Camera>().set_search(CameraSearch::Looking);
                });
                found
            }
            Nearby::Unavailable(error) => {
                self.with(|window| {
                    let texts = window.global::<Texts>();
                    let (problem, advice) = match &error {
                        BluetoothError::Off => (
                            texts.invoke_bluetooth_off(),
                            texts.invoke_turn_bluetooth_on(),
                        ),
                        BluetoothError::Missing => {
                            (texts.invoke_no_bluetooth(), texts.invoke_bluetooth_needed())
                        }
                        BluetoothError::NotAllowed => (
                            texts.invoke_bluetooth_not_allowed(),
                            texts.invoke_allow_bluetooth(),
                        ),
                        BluetoothError::Other(reason) => {
                            (texts.invoke_bluetooth_silent(), reason.into())
                        }
                    };
                    let camera = window.global::<Camera>();
                    camera.set_problem(problem);
                    camera.set_advice(advice);
                    camera.set_not_allowed(error == BluetoothError::NotAllowed);
                    camera.set_search(CameraSearch::Failed);
                });
                Vec::new()
            }
        };
        self.self_timer.show_nearby(&found);
        // The details of a camera that is gone make no sense.
        self.with(|window| {
            let shell = window.global::<Shell>();
            let chosen = window.global::<Camera>().get_chosen();
            if shell.get_dialog() == DialogKind::CameraInfo && chosen >= as_int(found.len()) {
                shell.set_dialog(DialogKind::None);
            }
        });
        self.with(|window| {
            let texts = window.global();
            let cards = found.iter().map(|camera| card(&texts, camera));
            update(&self.cameras, cards.collect());
        });
        self.found.replace(found);
    }

    pub(crate) fn show_owner(&self, key: Option<OwnerToken>) {
        self.with(|window| window.global::<Owner>().set_has_key(key.is_some()));
        self.key.replace(key);
    }

    /// Whether this is a key. The one that is in use already changes nothing.
    fn use_key(&self, text: &str) -> bool {
        let Some(key) = OwnerToken::from_text(text) else {
            return false;
        };
        if self.key.borrow().as_ref() != Some(&key) {
            (self.send)(Command::UseKey(key));
        }
        true
    }

    pub(crate) fn show_self_timer(&self, update: self_timer::Update) {
        self.self_timer.show(update);
    }

    /// A camera of the list, and its line for the top of a page. The page that
    /// opens for it knows whether the camera is a ONE75.
    fn camera(&self, index: i32) -> Option<(DeviceId, SharedString)> {
        let found = self.found.borrow();
        let camera = found.get(usize::try_from(index).ok()?)?;
        let window = self.window.upgrade()?;
        let one75 = camera.state.model == Model::One75;
        window.global::<Camera>().set_beta(one75);
        let line = texts::camera_line(&window.global(), &camera.state);
        Some((camera.device.clone(), line))
    }

    fn open(&self, index: i32) {
        let Some((device, line)) = self.camera(index) else {
            return;
        };
        self.chosen.replace(Some(device));
        self.with(|window| {
            let unload = window.global::<Unload>();
            unload.set_camera(line);
            unload.set_step(UnloadStep::Choose);
            // Not before somebody has seen it work with a real ONE75.
            unload.set_delete_after(!window.global::<Camera>().get_beta());
            unload.set_wanted(Wanted::Jpg);
            unload.set_open(true);
        });
    }

    fn close(&self) {
        if self.transferring.get() {
            return;
        }
        self.chosen.take();
        self.with(|window| {
            let unload = window.global::<Unload>();
            unload.set_open(false);
            // Not kept longer than needed.
            unload.set_network("".into());
            unload.set_password("".into());
        });
    }

    fn go_to(&self, step: UnloadStep) {
        self.with(|window| {
            let unload = window.global::<Unload>();
            unload.set_mistake("".into());
            unload.set_step(step);
        });
    }

    fn choose(&self, own_network: bool) {
        let nothing_saved = self.saved.row_count() == 0;
        self.with(|window| {
            let unload = window.global::<Unload>();
            let (network, password) = if own_network {
                (ACCESS_POINT_NAME, ACCESS_POINT_PASSWORD)
            } else {
                ("", "")
            };
            unload.set_own_network(own_network);
            unload.set_picked(if own_network || nothing_saved { -1 } else { 0 });
            unload.set_network(network.into());
            unload.set_password(password.into());
        });
        self.go_to(UnloadStep::Form);
    }

    fn start(&self) {
        let Some(device) = self.chosen.borrow().clone() else {
            return;
        };
        self.with(|window| {
            let unload = window.global::<Unload>();
            let own_network = unload.get_own_network();
            // The engine knows the passwords of saved networks.
            let saved = if own_network {
                None
            } else {
                self.saved_name(unload.get_picked())
            };
            let order = Order {
                device,
                mode: if own_network {
                    WifiMode::AccessPoint
                } else {
                    WifiMode::Station
                },
                network: saved.clone().unwrap_or_else(|| unload.get_network()).into(),
                password: if saved.is_some() {
                    String::new()
                } else {
                    unload.get_password().into()
                },
                wanted: match unload.get_wanted() {
                    Wanted::Both => transfer::Wanted::Both,
                    Wanted::Raw => transfer::Wanted::Raw,
                    Wanted::Jpg => transfer::Wanted::Jpg,
                },
                delete_after: unload.get_delete_after(),
            };
            if saved.is_none()
                && let Err(mistake) = order.check()
            {
                return unload.set_mistake(texts::problem(&window.global(), &mistake));
            }
            self.phase.set(Phase::default());
            self.scene.take();
            unload.set_cancelling(false);
            unload.set_message("".into());
            unload.set_progress(0.0);
            unload.set_files_done(0);
            unload.set_files_total(0);
            unload.set_current_file("".into());
            unload.set_step(UnloadStep::Running);
            self.transferring.set(true);
            (self.send)(if saved.is_some() {
                Command::TransferWithSaved(order)
            } else {
                Command::Transfer(order)
            });
        });
    }

    pub(crate) fn show_transfer(&self, update: Update) {
        let progress = match update {
            Update::Progress(progress) => progress,
            // The page shows only how far it is, and the engine keeps the
            // network for itself.
            Update::Line(_) | Update::NetworkWorks => return,
        };
        self.phase.set(progress.phase);
        self.with(|window| {
            let unload = window.global::<Unload>();
            unload.set_message(texts::step(&window.global(), progress.step));
            let done = progress.files_done as f32 + progress.current_part;
            unload.set_progress(done / progress.files_total.max(1) as f32);
            unload.set_files_done(as_int(progress.files_done));
            unload.set_files_total(as_int(progress.files_total));
            unload.set_current_file(progress.current_file.into());
        });
    }

    fn saved_name(&self, index: i32) -> Option<SharedString> {
        self.saved.row_data(usize::try_from(index).ok()?)
    }

    /// Shows other saved networks. The chosen one stays chosen, also when it
    /// was typed a moment ago.
    pub(crate) fn show_networks(&self, names: &[String]) {
        self.with(|window| {
            let unload = window.global::<Unload>();
            let picked = unload.get_picked();
            let name = self.saved_name(picked);
            let name = name.unwrap_or_else(|| unload.get_network());
            let position = names.iter().position(|other| **other == *name);
            self.saved
                .set_vec(names.iter().map(SharedString::from).collect::<Vec<_>>());
            if !unload.get_own_network() {
                let first = if names.is_empty() || picked < 0 {
                    -1
                } else {
                    0
                };
                unload.set_picked(position.map_or(first, as_int));
            }
        });
    }

    fn draw(&self, width: f32, height: f32) {
        self.with(|window| {
            let unload = window.global::<Unload>();
            let act = match (unload.get_step(), self.phase.get()) {
                (UnloadStep::Done, _) => Act::Done,
                (UnloadStep::Failed, _) => Act::Failed,
                (_, Phase::Connecting) => Act::Connecting,
                (_, Phase::Wifi) => Act::Wifi,
                (_, Phase::Listing) => Act::Listing,
                (_, Phase::Downloading) => Act::Downloading,
                (_, Phase::Deleting) => Act::Deleting,
            };
            let theme = window.global::<Theme>();
            let palette = Palette {
                ink: theme.get_text(),
                accent: theme.get_accent(),
                brand: theme.get_brand(),
                soft: theme.get_soft(),
                track: theme.get_surface_cream(),
                card: theme.get_surface(),
            };
            let scale = window.window().scale_factor();
            let picture = self.scene.borrow_mut().draw(
                (width * scale, height * scale),
                act,
                unload.get_progress(),
                &palette,
            );
            if let Some(picture) = picture {
                unload.set_picture(picture);
            }
        });
    }

    pub(crate) fn transfer_ended(&self, outcome: TransferOutcome) {
        self.transferring.set(false);
        self.with(|window| {
            let texts = window.global::<Texts>();
            let (step, message) = match &outcome {
                TransferOutcome::Done(report) => (UnloadStep::Done, summary(&texts, report)),
                TransferOutcome::Cancelled => {
                    (UnloadStep::Failed, texts.invoke_transfer_cancelled())
                }
                TransferOutcome::Failed(reason) => {
                    (UnloadStep::Failed, texts::problem(&texts, reason))
                }
            };
            let unload = window.global::<Unload>();
            unload.set_message(message);
            unload.set_current_file("".into());
            unload.set_cancelling(false);
            unload.set_step(step);
            if outcome == TransferOutcome::Failed(Problem::NotOwner) {
                window.global::<Shell>().set_dialog(DialogKind::NotOwner);
            }
        });
    }
}

/// What a finished transfer achieved, in full sentences.
fn summary(texts: &Texts, report: &Report) -> SharedString {
    let summary = texts.invoke_summary(
        as_int(report.downloaded),
        as_int(report.skipped),
        as_int(report.deleted),
        as_int(report.failed.len()),
        as_int(report.not_deleted),
        report.kept_all,
    );
    match report.hours_left {
        Some(hours) => format!("{summary}\n{}", texts.invoke_wait(hours.into())),
        None => summary,
    }
}

fn card(texts: &Texts, camera: &NearbyCamera) -> CameraCard {
    let state = &camera.state;
    let name = match state.model {
        Model::One35V2 => "Flashback ONE35 V2",
        Model::One75 => "Flashback ONE75",
        Model::One35 => "Flashback ONE35",
        Model::Other(_) => "Flashback camera",
    };
    let field = |label, value| InfoField { label, value };
    let mut fields = vec![
        field(texts.invoke_serial_number(), format!("{}", state.serial)),
        field(texts.invoke_model(), name.into()),
        field(texts.invoke_firmware(), format!("{}", state.firmware)),
        field(
            texts.invoke_battery(),
            format!("{}%", state.battery_percent),
        ),
        field(
            texts.invoke_charging(),
            texts.invoke_yes_or_no(state.charging),
        ),
        field(
            texts.invoke_shutter(),
            texts.invoke_armed_or_fired(state.wound),
        ),
        field(texts.invoke_signal(), format!("{} dBm", camera.signal)),
    ];
    if let Some(length) = state.roll_length {
        let shots = texts.invoke_shots_of(state.shots_remaining.into(), length.into());
        fields.insert(3, field(texts.invoke_shots_left(), shots));
    }
    CameraCard {
        name: name.into(),
        serial: texts::serial(state),
        variant: state.variant.min(LAST_VARIANT).into(),
        one75: state.model == Model::One75,
        black: state.variant == BLACK_ONE75,
        battery: state.battery_percent.into(),
        charging: state.charging,
        shots: state.shots_remaining.into(),
        armed: state.wound,
        self_timer: self_timer::supported(state) && state.shots_remaining > 0,
        fields: ModelRc::new(VecModel::from(fields)),
    }
}
