//! The page of the self-timer.

use std::cell::RefCell;
use std::rc::Rc;

use flashback_core::app::Command;
use flashback_core::discovery::Camera as NearbyCamera;
use flashback_core::messages::Problem;
use flashback_core::ports::camera::DeviceId;
use flashback_core::self_timer::{DELAYS, Order, Readiness, USUAL_DELAY, Update};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use crate::rows::as_int;
use crate::{
    AppWindow, DialogKind, SelfTimer, SelfTimerCamera, SelfTimerPhase, Shell, Texts, scene, texts,
};

pub(crate) struct SelfTimerPage {
    window: Weak<AppWindow>,
    send: Rc<dyn Fn(Command)>,
    /// The camera of the open page.
    chosen: RefCell<Option<DeviceId>>,
}

impl SelfTimerPage {
    pub(crate) fn connect(window: &AppWindow, send: Rc<dyn Fn(Command)>) -> Rc<Self> {
        let page = Rc::new(Self {
            window: window.as_weak(),
            send,
            chosen: RefCell::default(),
        });
        let timer = window.global::<SelfTimer>();
        let texts = window.global::<Texts>();
        let model = DELAYS.map(i32::from);
        timer.set_delays(ModelRc::new(VecModel::from(model.to_vec())));
        let names = model.map(|seconds| texts.invoke_delay(seconds));
        timer.set_delay_names(ModelRc::new(VecModel::from(names.to_vec())));
        let usual = DELAYS.iter().position(|delay| *delay == USUAL_DELAY);
        timer.set_picked(as_int(usual.unwrap_or_default()));
        timer.on_ring(|side, part, ink, track| {
            scene::countdown(side, part, ink, track).unwrap_or_default()
        });
        timer.on_start({
            let page = page.clone();
            move || page.start()
        });
        timer.on_cancel({
            let page = page.clone();
            move || (page.send)(Command::CancelSelfTimer)
        });
        timer.on_close({
            let page = page.clone();
            move || page.close()
        });
        page
    }

    fn with(&self, change: impl FnOnce(&AppWindow, &SelfTimer)) {
        if let Some(window) = self.window.upgrade() {
            change(&window, &window.global());
        }
    }

    pub(crate) fn open(&self, device: DeviceId, found: &[NearbyCamera]) {
        self.chosen.replace(Some(device));
        self.show_nearby(found);
        self.with(|_, timer| {
            timer.set_problem("".into());
            timer.set_open(true);
        });
    }

    /// Nobody waits for the photo any more.
    fn close(&self) {
        (self.send)(Command::CancelSelfTimer);
        self.chosen.take();
        self.with(|_, timer| timer.set_open(false));
    }

    fn start(&self) {
        let Some(device) = self.chosen.borrow().clone() else {
            return;
        };
        self.with(|_, timer| {
            let picked = usize::try_from(timer.get_picked()).unwrap_or_default();
            let ready = timer.get_state() == SelfTimerCamera::Ready;
            if ready && timer.get_phase() == SelfTimerPhase::Idle {
                timer.set_problem("".into());
                (self.send)(Command::StartSelfTimer(Order {
                    device,
                    delay: DELAYS.get(picked).copied().unwrap_or(USUAL_DELAY),
                }));
            }
        });
    }

    pub(crate) fn show_nearby(&self, found: &[NearbyCamera]) {
        let chosen = self.chosen.borrow();
        let Some(device) = &*chosen else {
            return;
        };
        let camera = found.iter().find(|camera| camera.device == *device);
        let state = match camera.map(|camera| Readiness::of(&camera.state)) {
            None => SelfTimerCamera::Searching,
            Some(Readiness::NotWound) => SelfTimerCamera::NotWound,
            Some(Readiness::NoShots) => SelfTimerCamera::NoShots,
            Some(Readiness::Ready) => SelfTimerCamera::Ready,
        };
        self.with(|window, timer| {
            if let Some(camera) = camera {
                timer.set_camera(texts::camera_line(&window.global(), &camera.state));
            }
            if timer.get_state() != state {
                timer.set_state(state);
                // Something was done about it.
                timer.set_problem("".into());
            }
        });
    }

    pub(crate) fn show(&self, update: Update) {
        self.with(|window, timer| match update {
            Update::Counting(left) => {
                timer.set_left(left.into());
                timer.set_phase(SelfTimerPhase::Counting);
            }
            Update::Firing => timer.set_phase(SelfTimerPhase::Firing),
            Update::Taken => timer.set_phase(SelfTimerPhase::Taken),
            Update::Failed(reason) => {
                timer.set_problem(texts::problem(&window.global(), &reason));
                if reason == Problem::NotOwner && timer.get_open() {
                    window.global::<Shell>().set_dialog(DialogKind::NotOwner);
                }
            }
            Update::Ended => timer.set_phase(SelfTimerPhase::Idle),
        });
    }
}
