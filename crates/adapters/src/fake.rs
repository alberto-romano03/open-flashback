//! A simulated camera: Bluetooth, Wi-Fi and a real web server on this
//! computer. It follows `docs/PROTOCOL.md` and can misbehave on request.
//!
//! It proves that the app follows the protocol as documented. It cannot prove
//! that a real camera does.

use std::collections::HashSet;
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use flashback_ports::camera::{
    Bluetooth, BluetoothError, CameraLink, DeviceId, JoinedWifi, LinkError, Scan, ScanEvent,
    ScanSink, Sighting, WifiError, WifiJoiner,
};
use flashback_ports::clock::Clock;
use flashback_ports::datetime::LocalDateTime;
use flashback_ports::filters::{FilterDetails, FilterStore, OwnFilter};
use flashback_ports::networks::{NetworkStore, NetworkStoreError, SavedNetwork};
use flashback_ports::notifier::{Notifier, NotifyError, Reminder};
use flashback_ports::owner::{TokenError, TokenSource, TokenStore};

const DEVICE: &str = "fake-camera";
const ADVERTISE_EVERY: Duration = Duration::from_millis(500);
/// Serial number of the simulated camera.
pub const SERIAL: u32 = 123_456_789;

/// One file on the camera.
#[derive(Debug, Clone)]
pub struct FakeFile {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
}

/// How the camera behaves. Tests change it while it runs.
#[derive(Debug, Clone)]
pub struct Behaviour {
    /// 310 for a ONE35 V2, 373 for a ONE75.
    pub model: u16,
    /// The colour of its body.
    pub variant: u16,
    /// Minor version and patch.
    pub firmware: (u8, u8),
    /// Shots on a new roll.
    pub roll_length: u16,
    pub bluetooth: Option<BluetoothError>,
    /// `None` accepts any token, and the first one becomes the owner.
    pub owner: Option<[u8; 16]>,
    /// `None` accepts any password.
    pub wifi_password: Option<String>,
    /// What the status says once the camera is connected; `false` never
    /// reports an address.
    pub reports_address: bool,
    /// Status reads that fail before the first one that works.
    pub unreadable_status: usize,
    /// The computer cannot find the camera's own network.
    pub network_hidden: bool,
    pub raw: Vec<FakeFile>,
    pub jpg: Vec<FakeFile>,
    /// Body of `/params`; `None` answers with an error.
    pub params: Option<String>,
    /// The answer to a write that sets the clock is an error.
    pub refuses_clock: bool,
    /// Status of the reply when the folder of the DNGs is listed.
    pub raw_folder_status: u16,
    /// Status of the reply when the JPG folder is listed.
    pub jpg_folder_status: u16,
    /// Leave the sizes out of listings.
    pub hide_sizes: bool,
    /// Send only half of these files, as often as given.
    pub cut_off: Vec<(String, usize)>,
    /// Stop answering after this many downloads.
    pub dies_after: Option<usize>,
    /// Pause after each 64 KB.
    pub slowness: Duration,
    /// Files that refuse to be deleted.
    pub protected: HashSet<String>,
    /// The shutter can fire. Every photo changes that.
    pub wound: bool,
    /// Somebody winds the camera again this long after a photo.
    pub rewound_after: Option<Duration>,
}

impl Default for Behaviour {
    fn default() -> Self {
        Self {
            model: 310,
            variant: 5,
            firmware: (9, 6),
            roll_length: 27,
            bluetooth: None,
            owner: None,
            wifi_password: None,
            reports_address: true,
            unreadable_status: 0,
            network_hidden: false,
            raw: Vec::new(),
            jpg: Vec::new(),
            params: Some(
                r##"{"film_type_id":7,"film_type_name":"#flashbackgold","length":27}"##.to_owned(),
            ),
            refuses_clock: false,
            raw_folder_status: 200,
            jpg_folder_status: 200,
            hide_sizes: false,
            cut_off: Vec::new(),
            dies_after: None,
            slowness: Duration::ZERO,
            protected: HashSet::new(),
            wound: true,
            rewound_after: None,
        }
    }
}

#[derive(Default)]
struct State {
    behaviour: Behaviour,
    log: Vec<String>,
    linked: bool,
    authorised: bool,
    password: String,
    /// What the clock was set to.
    time: Option<u64>,
    /// The Wi-Fi of the camera works.
    online: bool,
    /// 1 joins a network, 2 opens one.
    mode: u8,
    /// This computer uses the camera's network.
    joined: bool,
    downloads: usize,
    /// Photos taken, as advertised. The firmware counts its DNGs, not its
    /// JPEGs. Here it counts again when the session ends.
    taken: usize,
    fired_at: Option<Instant>,
}

impl State {
    /// Takes a photo that looks like the last one.
    fn shoot(&mut self) -> Result<(), LinkError> {
        if !self.behaviour.wound {
            return Err(LinkError::Refused(0x82));
        }
        self.behaviour.wound = false;
        self.fired_at = Some(Instant::now());
        self.taken += 1;
        let number = self.behaviour.raw.len() + 1;
        let copy = |files: &mut Vec<FakeFile>, kind: &str| {
            if let Some(last) = files.last().cloned() {
                files.push(FakeFile {
                    name: format!("SN{SERIAL}_{number:05}.{kind}"),
                    bytes: last.bytes,
                });
            }
        };
        copy(&mut self.behaviour.raw, "dng");
        copy(&mut self.behaviour.jpg, "jpg");
        Ok(())
    }

    fn wind(&mut self) {
        let (fired, pause) = (self.fired_at, self.behaviour.rewound_after);
        if let (Some(fired), Some(pause)) = (fired, pause)
            && fired.elapsed() >= pause
        {
            self.behaviour.wound = true;
            self.fired_at = None;
        }
    }

    fn count(&mut self) {
        self.taken = self.behaviour.raw.len();
    }
}

/// The camera and everything around it. Clones are the same camera.
#[derive(Clone)]
pub struct FakeCamera {
    state: Arc<Mutex<State>>,
    address: SocketAddr,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakeCamera {
    /// Starts the web server; it runs until the program ends.
    pub fn start(behaviour: Behaviour) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let camera = Self {
            state: Arc::new(Mutex::new(State {
                taken: behaviour.raw.len(),
                behaviour,
                ..State::default()
            })),
            address: listener.local_addr()?,
        };
        let state = camera.state.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = state.clone();
                thread::spawn(move || {
                    // The app closing the connection is normal.
                    let _ = serve(&state, &stream);
                });
            }
        });
        Ok(camera)
    }

    /// Where the web server is.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn device(&self) -> DeviceId {
        DeviceId(DEVICE.to_owned())
    }

    pub fn change(&self, change: impl FnOnce(&mut Behaviour)) {
        let mut state = lock(&self.state);
        change(&mut state.behaviour);
        state.count();
    }

    /// What happened so far, one line for each step. Clears the list.
    pub fn take_log(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.state).log)
    }

    /// What the clock was set to, in seconds.
    pub fn time(&self) -> Option<u64> {
        lock(&self.state).time
    }

    /// Names of the files that are still on the camera.
    pub fn files(&self) -> Vec<String> {
        let state = lock(&self.state);
        let all = state.behaviour.raw.iter().chain(&state.behaviour.jpg);
        all.map(|file| file.name.clone()).collect()
    }

    fn advertisement(&self) -> Vec<u8> {
        let mut state = lock(&self.state);
        state.wind();
        let camera = &state.behaviour;
        let mut data = Vec::new();
        data.extend_from_slice(&camera.model.to_le_bytes());
        data.extend_from_slice(&SERIAL.to_le_bytes());
        data.extend_from_slice(&camera.variant.to_le_bytes());
        data.extend_from_slice(&7_u32.to_le_bytes());
        let taken = u16::try_from(state.taken).unwrap_or(u16::MAX);
        let left = camera.roll_length.saturating_sub(taken);
        data.extend_from_slice(&left.to_le_bytes());
        let (minor, patch) = camera.firmware;
        data.extend_from_slice(&[87, u8::from(camera.wound) << 3, 0, 0, minor, patch]);
        if camera.firmware >= (9, 9) {
            data.extend_from_slice(&camera.roll_length.to_le_bytes());
        }
        data
    }
}

/// Dropping the sender wakes and ends the thread.
struct FakeScan(#[allow(dead_code, reason = "only dropped")] mpsc::Sender<()>);

impl Scan for FakeScan {}

impl Bluetooth for FakeCamera {
    fn scan(&self, _company: u16, sink: ScanSink) -> Result<Box<dyn Scan>, BluetoothError> {
        if let Some(error) = lock(&self.state).behaviour.bluetooth.clone() {
            return Err(error);
        }
        lock(&self.state).log.push("scan".to_owned());
        let (stop, stopped) = mpsc::channel::<()>();
        let camera = self.clone();
        thread::spawn(move || {
            while stopped.recv_timeout(ADVERTISE_EVERY / 5) == Err(mpsc::RecvTimeoutError::Timeout)
            {
                if let Some(error) = lock(&camera.state).behaviour.bluetooth.clone() {
                    sink(ScanEvent::Stopped(error));
                    return;
                }
                sink(ScanEvent::Seen(Sighting {
                    device: camera.device(),
                    data: camera.advertisement(),
                    signal: -48,
                }));
                if stopped.recv_timeout(ADVERTISE_EVERY) != Err(mpsc::RecvTimeoutError::Timeout) {
                    return;
                }
            }
        });
        Ok(Box::new(FakeScan(stop)))
    }

    fn connect(&self, device: &DeviceId, _service: u128) -> Result<Box<dyn CameraLink>, LinkError> {
        let mut state = lock(&self.state);
        if *device != self.device() || state.behaviour.bluetooth.is_some() {
            return Err(LinkError::Unreachable);
        }
        state.log.push("connect".to_owned());
        state.linked = true;
        state.authorised = false;
        state.online = false;
        state.downloads = 0;
        Ok(Box::new(FakeLink(self.state.clone())))
    }
}

struct FakeLink(Arc<Mutex<State>>);

impl Drop for FakeLink {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.log.push("disconnect".to_owned());
        state.linked = false;
        state.online = false;
    }
}

/// The part of the characteristic's id that differs.
fn short(characteristic: u128) -> u16 {
    (characteristic >> 96) as u16
}

impl CameraLink for FakeLink {
    fn write(&self, characteristic: u128, value: &[u8]) -> Result<(), LinkError> {
        let mut state = lock(&self.0);
        let id = short(characteristic);
        state.log.push(format!("write {id:04x}"));
        if id == 0xfb00 {
            let owner = state.behaviour.owner;
            state.authorised = value.len() == 16 && owner.is_none_or(|owner| owner == value);
            return if state.authorised {
                state.behaviour.owner = value.try_into().ok();
                Ok(())
            } else {
                Err(LinkError::Refused(0x08))
            };
        }
        if !state.authorised {
            return Err(LinkError::Refused(0x08));
        }
        match id {
            0xfb01 => state.mode = value.first().copied().unwrap_or_default(),
            0xfb11 if value == [1] => return state.shoot(),
            0xfb23 if state.behaviour.refuses_clock => return Err(LinkError::Refused(0x03)),
            0xfb23 => state.time = value.try_into().ok().map(u64::from_le_bytes),
            0xfb06 => state.password = String::from_utf8_lossy(value).into_owned(),
            0xfb04 => {
                let expected = &state.behaviour.wifi_password;
                state.online =
                    state.mode == 2 || expected.as_ref().is_none_or(|it| *it == state.password);
            }
            _ => {}
        }
        Ok(())
    }

    fn read(&self, characteristic: u128) -> Result<Vec<u8>, LinkError> {
        let mut state = lock(&self.0);
        if short(characteristic) != 0xfb02 {
            return Err(LinkError::Refused(0x02));
        }
        if state.behaviour.unreadable_status > 0 {
            state.behaviour.unreadable_status -= 1;
            return Err(LinkError::Unreachable);
        }
        Ok(match (state.online, state.behaviour.reports_address) {
            (true, true) => vec![1, 127, 0, 0, 1],
            (true, false) => vec![0, 0],
            (false, _) => vec![0, 202],
        })
    }
}

impl WifiJoiner for FakeCamera {
    fn join(
        &self,
        name: &str,
        _password: &str,
        _cancel: &AtomicBool,
    ) -> Result<Box<dyn JoinedWifi>, WifiError> {
        let mut state = lock(&self.state);
        if state.behaviour.network_hidden || !state.online {
            return Err(WifiError::NotFound);
        }
        state.log.push(format!("join {name}"));
        state.joined = true;
        Ok(Box::new(FakeJoined(self.state.clone())))
    }
}

struct FakeJoined(Arc<Mutex<State>>);

impl JoinedWifi for FakeJoined {}

impl Drop for FakeJoined {
    fn drop(&mut self) {
        let mut state = lock(&self.0);
        state.log.push("restore network".to_owned());
        state.joined = false;
    }
}

/// Answers requests until the connection ends.
fn serve(state: &Mutex<State>, stream: &TcpStream) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    loop {
        let mut request = String::new();
        if reader.read_line(&mut request)? == 0 {
            return Ok(());
        }
        let mut header = String::new();
        while reader.read_line(&mut header)? > 2 {
            header.clear();
        }
        let mut words = request.split_whitespace();
        let (method, path) = (
            words.next().unwrap_or_default(),
            words.next().unwrap_or_default(),
        );

        let reply = {
            let mut state = lock(state);
            // The real camera leaves the Wi-Fi when Bluetooth disconnects.
            let died = state
                .behaviour
                .dies_after
                .is_some_and(|limit| state.downloads >= limit);
            let reachable = state.online && (state.mode != 2 || state.joined);
            if !state.linked || !reachable || died {
                return stream.shutdown(Shutdown::Both);
            }
            state.log.push(format!("{method} {path}"));
            answer(&mut state, method, path)
        };
        let mut writer = stream;
        write!(
            writer,
            "HTTP/1.1 {} X\r\nContent-Length: {}\r\n\r\n",
            reply.status,
            reply.body.len()
        )?;
        for piece in reply.body[..reply.sent].chunks(64 * 1024) {
            writer.write_all(piece)?;
            thread::sleep(reply.slowness);
        }
        if reply.sent < reply.body.len() {
            return stream.shutdown(Shutdown::Both);
        }
    }
}

struct Reply {
    status: u16,
    body: Arc<Vec<u8>>,
    /// Bytes of the body to send before the connection breaks.
    sent: usize,
    slowness: Duration,
}

impl Reply {
    fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        let body = Arc::new(body.into());
        Self {
            status,
            sent: body.len(),
            body,
            slowness: Duration::ZERO,
        }
    }
}

fn answer(state: &mut State, method: &str, path: &str) -> Reply {
    const JPG: &str = "/files/UNPROCESSED_JPG/";
    if (method, path) == ("POST", "/terminate") {
        state.count();
        // Nothing may be asked after this.
        state.online = false;
        return Reply::new(200, "");
    }
    let behaviour = &mut state.behaviour;
    match (method, path) {
        ("GET", "/camera") => {
            let (model, variant) = (behaviour.model, behaviour.variant);
            let (minor, patch) = behaviour.firmware;
            let body = format!(
                r#"{{"modelId":{model},"variantId":{variant},"serialNumber":"{SERIAL}","firmwareVersion":"0.{minor}.{patch}"}}"#
            );
            return Reply::new(200, body);
        }
        ("GET", "/params") => {
            return match &behaviour.params {
                Some(body) => Reply::new(200, body.as_bytes()),
                None => Reply::new(500, ""),
            };
        }
        ("GET", "/files/") if behaviour.raw_folder_status != 200 => {
            return Reply::new(behaviour.raw_folder_status, "");
        }
        ("GET", "/files/") => return Reply::new(200, listing(behaviour, &behaviour.raw, true)),
        ("GET", JPG) if behaviour.jpg_folder_status != 200 => {
            return Reply::new(behaviour.jpg_folder_status, "");
        }
        ("GET", JPG) => return Reply::new(200, listing(behaviour, &behaviour.jpg, false)),
        _ => {}
    }
    let (files, name) = match (path.strip_prefix(JPG), path.strip_prefix("/files/")) {
        (Some(name), _) => (&mut behaviour.jpg, name),
        (None, Some(name)) => (&mut behaviour.raw, name),
        (None, None) => return Reply::new(404, ""),
    };
    let Some(position) = files.iter().position(|file| file.name == name) else {
        return Reply::new(404, "");
    };
    if method == "DELETE" {
        if behaviour.protected.contains(name) {
            return Reply::new(500, "");
        }
        files.remove(position);
        return Reply::new(204, "");
    }
    state.downloads += 1;
    let body = files[position].bytes.clone();
    let cut = behaviour
        .cut_off
        .iter_mut()
        .find(|(cut, times)| cut == name && *times > 0);
    let sent = match cut {
        Some((_, times)) => {
            *times -= 1;
            body.len() / 2
        }
        None => body.len(),
    };
    Reply {
        status: 200,
        body,
        sent,
        slowness: behaviour.slowness,
    }
}

fn listing(behaviour: &Behaviour, files: &[FakeFile], root: bool) -> String {
    let mut contents = serde_json::Map::new();
    if root {
        contents.insert("UNPROCESSED_JPG".to_owned(), serde_json::json!({"t": "d"}));
    }
    for file in files {
        let details = if behaviour.hide_sizes {
            serde_json::json!({"t": "f"})
        } else {
            serde_json::json!({"t": "f", "s": file.bytes.len()})
        };
        contents.insert(file.name.clone(), details);
    }
    serde_json::json!({"c": contents}).to_string()
}

/// A clock whose waiting takes no time. It also moves on by itself, so that
/// real network timeouts still make sense.
pub struct FastClock {
    start: Instant,
    skipped: Mutex<Duration>,
    pub today: LocalDateTime,
}

impl FastClock {
    pub fn new(today: LocalDateTime) -> Self {
        Self {
            start: Instant::now(),
            skipped: Mutex::default(),
            today,
        }
    }
}

impl Clock for FastClock {
    fn now(&self) -> Duration {
        self.start.elapsed() + *self.skipped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn local(&self) -> LocalDateTime {
        self.today.clone()
    }

    fn unix(&self) -> u64 {
        1_786_000_000 + self.now().as_secs()
    }

    fn sleep(&self, duration: Duration) {
        *self.skipped.lock().unwrap_or_else(PoisonError::into_inner) += duration;
    }
}

/// Forgets the token when the program ends.
#[derive(Default)]
pub struct MemoryTokens(Mutex<Option<[u8; 16]>>);

impl TokenStore for MemoryTokens {
    fn load(&self) -> Result<Option<[u8; 16]>, TokenError> {
        Ok(*self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn save(&self, token: &[u8; 16]) -> Result<(), TokenError> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(*token);
        Ok(())
    }

    fn clear(&self) -> Result<(), TokenError> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}

/// Forgets the networks when the program ends.
#[derive(Default)]
pub struct MemoryNetworks(Mutex<Vec<SavedNetwork>>);

impl NetworkStore for MemoryNetworks {
    fn load(&self) -> Result<Vec<SavedNetwork>, NetworkStoreError> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }

    fn save(&self, networks: &[SavedNetwork]) -> Result<(), NetworkStoreError> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = networks.to_vec();
        Ok(())
    }
}

/// Always the same keys in the same order, so that every run is alike.
#[derive(Default)]
pub struct FakeTokens(AtomicU8);

impl FakeTokens {
    pub const FIRST: [u8; 16] = *b"made-up-key-no-0";
}

impl TokenSource for FakeTokens {
    fn generate(&self) -> Result<[u8; 16], TokenError> {
        let mut token = Self::FIRST;
        token[15] += self.0.fetch_add(1, Ordering::Relaxed) % 10;
        Ok(token)
    }
}

/// Simple looks, made up for tests and for trying the app without filters.
/// Like most users it has no extra files for Cine and Mono.
pub struct FakeFilters;

impl FilterStore for FakeFilters {
    fn find(&self, word: &str) -> io::Result<Option<Vec<u8>>> {
        static MADE: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());
        let Some(look) = look(word) else {
            return Ok(None);
        };
        let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, png)) = made.iter().find(|(name, _)| name == word) {
            return Ok(Some(png.clone()));
        }
        let png = filter(look)?;
        made.push((word.to_owned(), png.clone()));
        Ok(Some(png))
    }

    fn own(&self, _: &[&str]) -> io::Result<Vec<OwnFilter>> {
        Ok(Vec::new())
    }

    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(file)
    }

    fn add(&self, _: &str, _: &[u8], _: &FilterDetails) -> io::Result<String> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn describe(&self, _: &OwnFilter, _: &FilterDetails) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn replace(&self, _: &OwnFilter, _: &[u8], _: &FilterDetails) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn write(&self, file: &Path, picture: &[u8]) -> io::Result<()> {
        std::fs::write(file, picture)
    }

    fn folder(&self) -> PathBuf {
        PathBuf::new()
    }

    fn use_folder(&self, _: PathBuf) {}

    fn create_folder(&self) -> io::Result<()> {
        Ok(())
    }
}

type Colour = [f32; 3];

/// What a look does to a colour. All values go from 0 to 1.
fn look(word: &str) -> Option<fn(Colour) -> Colour> {
    /// Mixes two colours by brightness: one for the shadows, one for the lights.
    fn tint(colour: Colour, dark: Colour, light: Colour, share: f32) -> Colour {
        let [red, green, blue] = colour;
        let brightness = 0.2126 * red + 0.7152 * green + 0.0722 * blue;
        [0, 1, 2].map(|c| {
            let tone = dark[c] + (light[c] - dark[c]) * brightness;
            colour[c] + (tone - colour[c]) * share
        })
    }
    /// More contrast without cutting off lights and shadows.
    fn contrast(value: f32) -> f32 {
        0.5 * value + 0.5 * value * value * (3.0 - 2.0 * value)
    }
    Some(match word {
        "classic" => |colour| {
            tint(
                colour.map(contrast),
                [0.03, 0.06, 0.1],
                [1.0, 0.97, 0.9],
                0.2,
            )
        },
        "beta" => |colour| tint(colour, [0.13, 0.13, 0.16], [0.95, 0.94, 0.9], 0.45),
        "gold" => |colour| {
            tint(
                colour.map(contrast),
                [0.1, 0.04, 0.0],
                [1.0, 0.92, 0.7],
                0.3,
            )
        },
        "haze" => |colour| tint(colour, [0.25, 0.08, 0.4], [1.0, 0.8, 0.75], 0.4),
        _ => return None,
    })
}

/// A picture of 512 x 512 pixels with 64 x 64 x 64 colours; blue selects one
/// of the 8 x 8 tiles.
fn filter(look: fn(Colour) -> Colour) -> io::Result<Vec<u8>> {
    const SIDE: u32 = 512;
    let mut pixels = Vec::with_capacity(3 * (SIDE * SIDE) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let entry = [x % 64, y % 64, y / 64 * 8 + x / 64];
            let colour = look(entry.map(|value| value as f32 / 63.0));
            pixels.extend(colour.map(|value| (value * 255.0 + 0.5) as u8));
        }
    }
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, SIDE, SIDE);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer.write_image_data(&pixels).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(file)
}

/// Remembers what was planned instead of showing it.
#[derive(Default)]
pub struct FakeNotifier {
    /// `None` after it was cleared, and before the first plan.
    pub planned: Mutex<Option<Vec<Reminder>>>,
    /// Like a user who turned notifications off in the system settings.
    pub blocked: AtomicBool,
}

impl Notifier for FakeNotifier {
    fn plan(&self, reminders: &[Reminder]) -> Result<(), NotifyError> {
        *self.planned.lock().unwrap_or_else(PoisonError::into_inner) = Some(reminders.to_vec());
        if self.blocked.load(Ordering::Relaxed) {
            Err(NotifyError::TurnedOff)
        } else {
            Ok(())
        }
    }

    fn clear(&self) -> Result<(), NotifyError> {
        *self.planned.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}
