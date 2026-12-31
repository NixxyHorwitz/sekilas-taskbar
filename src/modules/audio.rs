//! Volume suara dan mikrofon. Satu thread kecil per modul yang bertanya ke Windows beberapa kali
//! per detik, dan baru dinyalakan saat modulnya dipakai.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose};
use crate::config::Config;
use crate::platform;
use crate::popup::Panel;
use crate::popup::audio::AudioPanel;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ};
use windows::Win32::System::Threading::*;
use windows::core::{Interface, PWSTR, Result};

const POLL: Duration = Duration::from_millis(500);
/// Selama pop-upnya terbuka.
const FAST: Duration = Duration::from_millis(200);
/// Perangkat bawaan bisa berganti, misalnya saat headset dipasang.
const RECHECK: Duration = Duration::from_secs(4);
/// Satu langkah roda mouse, dalam persen.
const STEP: i32 = 2;

const MUTE: u32 = 1;
const SETTINGS: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Kosong berarti tidak ada perangkatnya.
    pub level: Option<Level>,
    pub device: String,
    /// Aplikasi yang sedang bersuara. Hanya diisi selama pop-upnya terbuka.
    pub apps: Vec<App>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub percent: u32,
    pub muted: bool,
}

/// Satu program, walaupun membuka beberapa sesi suara sekaligus.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub level: Level,
}

pub enum Command {
    Set(u32),
    Step(i32),
    Mute,
    SetApp(String, u32),
    /// Senyap atau tidaknya sebuah program.
    MuteApp(String, bool),
}

#[derive(Clone)]
pub struct Worker {
    pub state: Arc<Mutex<State>>,
    sender: Sender<Command>,
    /// Terakhir kali pop-up meminta daftar aplikasi.
    watched: Arc<Mutex<Option<Instant>>>,
}

impl Worker {
    fn start(flow: EDataFlow) -> Self {
        let (sender, inbox) = channel();
        let worker = Self { state: Arc::default(), sender, watched: Arc::default() };
        let (state, watched) = (worker.state.clone(), worker.watched.clone());
        std::thread::spawn(move || run(flow, &state, &watched, &inbox));
        worker
    }

    pub fn send(&self, command: Command) {
        // Langsung terlihat, tanpa menunggu pembacaan berikutnya.
        if let Some(level) = &mut self.state.lock().unwrap().level {
            match &command {
                &Command::Set(percent) => (level.percent, level.muted) = (percent, false),
                &Command::Step(steps) => {
                    level.percent = (level.percent as i32 + steps * STEP).clamp(0, 100) as u32;
                    level.muted &= steps < 0;
                }
                Command::Mute => level.muted = !level.muted,
                _ => {}
            }
        }
        let _ = self.sender.send(command);
    }

    pub fn watch(&self) {
        *self.watched.lock().unwrap() = Some(Instant::now());
    }
}

struct Device {
    id: String,
    name: String,
    volume: IAudioEndpointVolume,
    sessions: Option<IAudioSessionManager2>,
}

fn open(devices: &IMMDeviceEnumerator, flow: EDataFlow, old: Option<Device>) -> Result<Device> {
    unsafe {
        let device = devices.GetDefaultAudioEndpoint(flow, eMultimedia)?;
        let id = take(device.GetId()?);
        if let Some(old) = old.filter(|d| d.id == id) {
            return Ok(old);
        }
        let name = device.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&PKEY_Device_FriendlyName));
        Ok(Device {
            id,
            name: name.map(|n| n.to_string()).unwrap_or_default(),
            volume: device.Activate(CLSCTX_ALL, None)?,
            sessions: device.Activate(CLSCTX_ALL, None).ok(),
        })
    }
}

/// Menyalin teks buatan COM lalu membebaskannya.
fn take(text: PWSTR) -> String {
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

impl Device {
    fn level(&self) -> Result<Level> {
        unsafe {
            let percent = (self.volume.GetMasterVolumeLevelScalar()? * 100.0).round() as u32;
            Ok(Level { percent, muted: self.volume.GetMute()?.as_bool() })
        }
    }

    fn set(&self, percent: u32) -> Result<()> {
        unsafe {
            self.volume.SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100.0, std::ptr::null())?;
            if percent > 0 { self.volume.SetMute(false, std::ptr::null()) } else { Ok(()) }
        }
    }

    fn each_app(&self, mut visit: impl FnMut(String, &ISimpleAudioVolume)) -> Option<()> {
        unsafe {
            let list = self.sessions.as_ref()?.GetSessionEnumerator().ok()?;
            for index in 0..list.GetCount().ok()? {
                let Ok(session) = list.GetSession(index).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                let expired = session.GetState().is_ok_and(|s| s == AudioSessionStateExpired);
                let (Ok(process), Ok(volume)) = (session.GetProcessId(), session.cast::<ISimpleAudioVolume>()) else { continue };
                if !expired && process != 0 {
                    visit(process_name(process), &volume);
                }
            }
        }
        Some(())
    }

    fn apps(&self) -> Vec<App> {
        let mut apps: Vec<App> = Vec::new();
        self.each_app(|name, volume| unsafe {
            let (Ok(level), Ok(muted)) = (volume.GetMasterVolume(), volume.GetMute()) else { return };
            if !apps.iter().any(|a| a.name == name) {
                let level = Level { percent: (level * 100.0).round() as u32, muted: muted.as_bool() };
                apps.push(App { name, level });
            }
        });
        apps
    }

    fn obey(&self, command: &Command) -> Result<()> {
        match command {
            &Command::Set(percent) => self.set(percent)?,
            &Command::Step(steps) => {
                let level = self.level()?;
                self.set((level.percent as i32 + steps * STEP).clamp(0, 100) as u32)?;
            }
            Command::Mute => unsafe { self.volume.SetMute(!self.level()?.muted, std::ptr::null())? },
            Command::SetApp(wanted, percent) => {
                self.each_app(|name, volume| unsafe {
                    if name == *wanted {
                        let _ = volume.SetMasterVolume((*percent).min(100) as f32 / 100.0, std::ptr::null());
                        let _ = volume.SetMute(false, std::ptr::null());
                    }
                });
            }
            Command::MuteApp(wanted, muted) => {
                self.each_app(|name, volume| unsafe {
                    if name == *wanted {
                        let _ = volume.SetMute(*muted, std::ptr::null());
                    }
                });
            }
        }
        Ok(())
    }
}

fn process_name(process: u32) -> String {
    let read = || unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process)?;
        let (mut path, mut length) = ([0u16; 1024], 1024);
        let done = QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(handle);
        done.map(|()| String::from_utf16_lossy(&path[..length as usize]))
    };
    let path = read().unwrap_or_default();
    let name = path.rsplit('\\').next().unwrap_or_default().trim_end_matches(".exe");
    let mut letters = name.chars();
    // Huruf depan besar supaya rapi: "spotify" menjadi "Spotify".
    letters.next().map_or("Suara lain".into(), |first| first.to_uppercase().chain(letters).collect())
}

fn run(flow: EDataFlow, shared: &Mutex<State>, watched: &Mutex<Option<Instant>>, inbox: &Receiver<Command>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let Ok(devices) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else { return };
    let mut device: Option<Device> = None;
    let mut checked: Option<Instant> = None;
    loop {
        if device.is_none() || checked.is_none_or(|t| t.elapsed() > RECHECK) {
            device = open(&devices, flow, device).ok();
            checked = Some(Instant::now());
        }
        let level = device.as_ref().and_then(|d| d.level().ok());
        if level.is_none() {
            device = None;
        }
        let open = watched.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let state = State {
            level,
            device: device.as_ref().map(|d| d.name.clone()).unwrap_or_default(),
            apps: device.as_ref().filter(|_| open).map(Device::apps).unwrap_or_default(),
        };
        let changed = std::mem::replace(&mut *shared.lock().unwrap(), state.clone()) != state;
        if changed {
            platform::wake();
        }
        let pause = if open { FAST } else if device.is_none() { RECHECK } else { POLL };
        match inbox.recv_timeout(pause) {
            Ok(first) => {
                // Selama penggeser ditarik, hanya tujuan terakhirnya yang penting.
                let mut commands: Vec<_> = std::iter::once(first).chain(inbox.try_iter()).collect();
                if commands.iter().all(|c| matches!(c, Command::Set(_))) {
                    commands.drain(..commands.len() - 1);
                }
                for command in &commands {
                    let _ = device.as_ref().map(|d| d.obey(command));
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn speaker(level: Option<Level>) -> char {
    match level {
        Some(Level { muted: false, percent }) if percent > 0 => match percent {
            1..=33 => '\u{E993}',
            34..=66 => '\u{E994}',
            _ => '\u{E995}',
        },
        _ => '\u{E74F}',
    }
}

const VOLUME_STYLES: &[Style] = &[
    ("geser", "Penggeser"),
    ("cincin", "Cincin"),
    ("ikon", "Ikon"),
    ("lencana", "Lencana"),
    ("kartu", "Kartu"),
    ("besar", "Angka besar"),
];

#[derive(Default)]
pub struct Volume {
    worker: Option<Worker>,
}

impl Module for Volume {
    fn id(&self) -> &'static str {
        "volume"
    }

    fn name(&self) -> &'static str {
        "Volume"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let level = self.worker.as_ref().and_then(|w| w.state.lock().unwrap().level);
        let on = level.is_some_and(|l| !l.muted);
        let percent = level.map_or(0, |l| l.percent);
        let value = if on { format!("{percent}%") } else if level.is_some() { "Senyap".into() } else { "–".into() };
        let glyph = speaker(level);
        let share = percent as f32 / 100.0;
        let ring = |text| Element::Mark {
            mark: Mark::Ring { level: if on { share } else { 0.0 }, text, glyph: Some(glyph), color: None },
            action: 0,
        };
        let text = |bottom: &str| Element::Info { glyph: None, top: value.clone(), bottom: bottom.into(), widest: "100%", action: 0 };
        let button = Element::Button { glyph, on, action: MUTE };
        match (self.style(cfg), detail) {
            ("geser", Detail::Full) => {
                vec![button, Element::Mark { mark: Mark::Slider { level: share, on }, action: 0 }, text("")]
            }
            ("geser", Detail::Compact) => vec![button, text("")],
            ("cincin", Detail::Full) => vec![ring(String::new()), text("Volume")],
            ("cincin", Detail::Compact) => vec![ring(String::new()), text("")],
            ("cincin", Detail::Mini) => vec![ring(String::new())],
            (_, Detail::Mini) => vec![Element::Icon { glyph, action: 0 }],
            (style, _) => {
                compose(style, detail, Reading { glyph, color: None, value: &value, short: &value, widest: "100%", caption: "Volume", action: 0 })
            }
        }
    }

    fn styles(&self) -> &'static [Style] {
        VOLUME_STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if self.worker.is_none() && cfg.shows(self.id()) {
            self.worker = Some(Worker::start(eRender));
        } else if !cfg.shows(self.id()) {
            self.worker = None;
        }
        None
    }

    fn click(&mut self, action: u32, _cfg: &Config) -> Clicked {
        match &self.worker {
            Some(worker) if action == MUTE => {
                worker.send(Command::Mute);
                Clicked::Done
            }
            _ => Clicked::OpenPopup,
        }
    }

    fn scroll(&mut self, steps: i32, _cfg: &Config) -> bool {
        if let Some(worker) = &self.worker {
            worker.send(Command::Step(steps));
        }
        true
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(AudioPanel::new(self.worker.clone()?)))
    }

    fn menu(&self, _cfg: &Config) -> Vec<MenuEntry> {
        let muted = self.worker.as_ref().and_then(|w| w.state.lock().unwrap().level).is_some_and(|l| l.muted);
        vec![MenuEntry::new("", "Senyapkan", MUTE, muted), MenuEntry::action("", '\u{E713}', "Setelan suara Windows", SETTINGS)]
    }

    fn menu_click(&mut self, id: u32, _cfg: &mut Config) {
        match (id, &self.worker) {
            (MUTE, Some(worker)) => worker.send(Command::Mute),
            _ => platform::open("ms-settings:sound", ""),
        }
    }
}

const OFF: u32 = 0xFF5F57;
const ON: u32 = 0x3FB96A;

#[derive(Default)]
pub struct Mic {
    worker: Option<Worker>,
}

impl Module for Mic {
    fn id(&self) -> &'static str {
        "mic"
    }

    fn name(&self) -> &'static str {
        "Mikrofon"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let level = self.worker.as_ref().and_then(|w| w.state.lock().unwrap().level);
        let (glyph, value, short, color) = match level {
            Some(Level { muted: true, .. }) => ('\u{F781}', "Mati", "Off", OFF),
            Some(_) => ('\u{E720}', "Nyala", "On", ON),
            None => ('\u{E720}', "Tidak ada", "–", 0x808890),
        };
        if detail == Detail::Mini && self.style(cfg) == "ikon" {
            return vec![Element::Icon { glyph, action: 0 }];
        }
        let reading = Reading { glyph, color: Some(color), value, short, widest: "Nyala", caption: "Mikrofon", action: 0 };
        let mut elements = compose(self.style(cfg), detail, reading);
        if let (Some(Element::Back { tint }), Some(Level { muted: true, .. })) = (elements.first_mut(), level) {
            *tint = Some((0x70FF_5F57, 0x40FF_5F57));
        }
        elements
    }

    fn styles(&self) -> &'static [Style] {
        TEXT_STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if self.worker.is_none() && cfg.shows(self.id()) {
            self.worker = Some(Worker::start(eCapture));
        } else if !cfg.shows(self.id()) {
            self.worker = None;
        }
        None
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        if let Some(worker) = &self.worker {
            worker.send(Command::Mute);
        }
        Clicked::Done
    }

    fn scroll(&mut self, steps: i32, _cfg: &Config) -> bool {
        if let Some(worker) = &self.worker {
            worker.send(Command::Step(steps));
        }
        true
    }

    fn menu(&self, _cfg: &Config) -> Vec<MenuEntry> {
        let muted = self.worker.as_ref().and_then(|w| w.state.lock().unwrap().level).is_some_and(|l| l.muted);
        vec![MenuEntry::new("", "Matikan mikrofon", MUTE, muted), MenuEntry::action("", '\u{E713}', "Setelan suara Windows", SETTINGS)]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        if id == MUTE {
            self.click(0, cfg);
        } else {
            platform::open("ms-settings:sound", "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_moves_before_windows_answers() {
        let (sender, _inbox) = channel();
        let state = State { level: Some(Level { percent: 99, muted: true }), ..State::default() };
        let worker = Worker { state: Arc::new(Mutex::new(state)), sender, watched: Arc::default() };
        let level = || worker.state.lock().unwrap().level.unwrap();
        worker.send(Command::Step(-1));
        assert_eq!(level(), Level { percent: 97, muted: true });
        worker.send(Command::Step(5));
        assert_eq!(level(), Level { percent: 100, muted: false });
        worker.send(Command::Set(40));
        worker.send(Command::Mute);
        assert_eq!((level(), speaker(Some(level()))), (Level { percent: 40, muted: true }, '\u{E74F}'));
    }

    /// Hanya membaca, tidak mengubah volume: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn reads_this_computers_volume() {
        let worker = Worker::start(eRender);
        worker.watch();
        std::thread::sleep(Duration::from_millis(800));
        let state = worker.state.lock().unwrap().clone();
        println!("{state:?}");
        assert!(state.level.is_some_and(|l| l.percent <= 100) && !state.device.is_empty());
    }
}
