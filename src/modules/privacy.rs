//! Tanda bahwa mikrofon atau kamera sedang dipakai, dan oleh siapa. Sumbernya catatan Windows
//! sendiri, yang juga dipakai halaman Privasi. Suara dan gambarnya tidak pernah disentuh.

use super::guard::friendly;
use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose, glyph};
use crate::config::Config;
use crate::platform;
use crate::popup::Panel;
use crate::popup::privacy::PrivacyPanel;
use std::sync::{Arc, Mutex, Weak};
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, WAIT_EVENT};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const STORE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore";
const UNPACKED: &str = "NonPackaged";
const GREEN: u32 = 0x1F9D55;
const CALM: u32 = 0x5B6472;
/// Selama ada yang memakai, dicek lagi kalau-kalau aplikasinya mati mendadak.
const RECHECK_MS: u32 = 10_000;
const FOREVER: u32 = u32::MAX;

const ALWAYS: u32 = 0;
const NOTIFY: u32 = 1;
const PERMISSIONS: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Device {
    Microphone,
    Camera,
}

impl Device {
    pub const ALL: [Self; 2] = [Self::Microphone, Self::Camera];

    fn key(self) -> &'static str {
        ["microphone", "webcam"][self as usize]
    }

    pub fn name(self) -> &'static str {
        ["Mikrofon", "Kamera"][self as usize]
    }

    pub fn glyph(self) -> char {
        ['\u{E720}', '\u{E722}'][self as usize]
    }
}

/// Satu aplikasi yang memakai atau pernah memakai sebuah perangkat.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    pub app: String,
    pub device: Device,
    pub active: bool,
    /// Kapan mulai dipakai, dalam menit UTC sejak 1 Januari 1970.
    pub since: i64,
}

struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        let access = KEY_READ | KEY_NOTIFY;
        (unsafe { RegOpenKeyExW(parent, &HSTRING::from(path), 0, access, &mut key) } == ERROR_SUCCESS).then_some(Self(key))
    }

    fn children(&self) -> Vec<String> {
        let name = |index| {
            let mut buffer = [0u16; 260];
            let mut length = buffer.len() as u32;
            let status = unsafe { RegEnumKeyExW(self.0, index, PWSTR(buffer.as_mut_ptr()), &mut length, None, PWSTR::null(), None, None) };
            (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
        };
        (0..).map_while(name).collect()
    }

    fn time(&self, child: &str, value: PCWSTR) -> Option<u64> {
        let (mut time, mut size) = (0u64, 8u32);
        let child = HSTRING::from(child);
        let status = unsafe { RegGetValueW(self.0, &child, value, RRF_RT_REG_QWORD, None, Some((&raw mut time).cast()), Some(&mut size)) };
        (status == ERROR_SUCCESS).then_some(time)
    }

    /// Menyalakan `event` begitu ada yang berubah di bawah kunci ini.
    fn watch(&self, event: HANDLE) -> bool {
        unsafe { RegNotifyChangeKeyValue(self.0, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, event, true) == ERROR_SUCCESS }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

/// FILETIME ke menit UTC sejak 1 Januari 1970.
fn minutes(time: u64) -> i64 {
    time as i64 / 600_000_000 - 11_644_473_600 / 60
}

/// "Microsoft.WindowsCamera_8wekyb3d8bbwe" menjadi "Windows Camera".
fn package_name(id: &str) -> String {
    let name = id.split('_').next().unwrap_or(id).rsplit('.').next().unwrap_or(id);
    let mut words = String::new();
    for c in name.chars() {
        if c.is_uppercase() && words.ends_with(char::is_lowercase) {
            words.push(' ');
        }
        words.push(c);
    }
    words
}

/// `running` memberi tahu apakah sebuah exe sedang berjalan.
fn read(device: Device, root: &Key, running: &dyn Fn(&str) -> bool) -> Vec<Use> {
    let mut uses = Vec::new();
    let mut add = |parent: &Key, child: &str, app: String, alive: bool| {
        let Some(start) = parent.time(child, w!("LastUsedTimeStart")).filter(|t| *t > 0) else { return };
        let active = parent.time(child, w!("LastUsedTimeStop")) == Some(0) && alive;
        uses.push(Use { app, device, active, since: minutes(start) });
    };
    for child in root.children() {
        if child != UNPACKED {
            add(root, &child, package_name(&child), true);
        }
    }
    if let Some(unpacked) = Key::open(root.0, UNPACKED) {
        for child in unpacked.children() {
            // Nama kuncinya adalah alamat exe dengan # sebagai pemisah folder.
            let exe = child.rsplit('#').next().unwrap_or(&child);
            let stem = exe.strip_suffix(".exe").unwrap_or(exe);
            let stop = unpacked.time(&child, w!("LastUsedTimeStop"));
            add(&unpacked, &child, friendly(stem), stop == Some(0) && running(stem));
        }
    }
    uses
}

/// Yang sedang aktif di depan, lalu dari yang terbaru.
fn read_all(keys: &[(Device, Key)]) -> Vec<Use> {
    let apps = std::cell::OnceCell::new();
    let running = |name: &str| apps.get_or_init(platform::running_apps).contains(&name.to_lowercase());
    let mut uses: Vec<Use> = keys.iter().flat_map(|(device, key)| read(*device, key, &running)).collect();
    uses.sort_by_key(|u| (!u.active, -u.since));
    uses
}

/// Dibaca sekali saat ditanya, tanpa pengamat.
pub fn microphone_busy() -> bool {
    let path = format!("{STORE}\\{}", Device::Microphone.key());
    let key = Key::open(HKEY_CURRENT_USER, &path).map(|key| (Device::Microphone, key));
    read_all(key.as_slice()).iter().any(|u| u.active)
}

pub type Uses = Arc<Mutex<Vec<Use>>>;

/// Menunggu Windows mencatat perubahan. Tidak ada yang dibaca selama tidak ada kabar.
fn run(shared: &Mutex<Vec<Use>>, stop: HANDLE) {
    let store = |device: Device| Key::open(HKEY_CURRENT_USER, &format!("{STORE}\\{}", device.key()));
    let keys: Vec<_> = Device::ALL.into_iter().filter_map(|d| Some((d, store(d)?))).collect();
    let Ok(changed) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
    let mut armed = true;
    loop {
        // Dipasang sebelum membaca, supaya perubahan di antaranya tidak terlewat.
        armed = armed && keys.iter().fold(!keys.is_empty(), |all, (_, key)| key.watch(changed) && all);
        let uses = read_all(&keys);
        let busy = uses.iter().any(|u| u.active);
        let old = std::mem::replace(&mut *shared.lock().unwrap(), uses.clone());
        if old != uses {
            platform::wake();
        }
        let pause = if busy || !armed { RECHECK_MS } else { FOREVER };
        if unsafe { WaitForMultipleObjects(&[stop, changed], false, pause) } == WAIT_EVENT(0) {
            break;
        }
        // Satu pemakaian menulis beberapa nilai sekaligus.
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    let _ = unsafe { CloseHandle(changed) };
}

/// Pegangan yang bisa dipindah ke thread pengamat.
struct Stop(isize);

impl Stop {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as _)
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle()) };
    }
}

/// Pengamat yang berjalan selama masih ada yang memegangnya. Semua yang butuh memakai yang sama.
pub struct Watcher {
    pub uses: Uses,
    stop: Arc<Stop>,
}

impl Watcher {
    pub fn shared() -> Option<Arc<Self>> {
        static RUNNING: Mutex<Weak<Watcher>> = Mutex::new(Weak::new());
        let mut running = RUNNING.lock().unwrap();
        if let Some(watcher) = running.upgrade() {
            return Some(watcher);
        }
        let stop = Arc::new(Stop(unsafe { CreateEventW(None, true, false, None) }.ok()?.0 as isize));
        let watcher = Arc::new(Self { uses: Uses::default(), stop: stop.clone() });
        let uses = watcher.uses.clone();
        std::thread::spawn(move || run(&uses, stop.handle()));
        *running = Arc::downgrade(&watcher);
        Some(watcher)
    }

    /// Mikrofon sedang dipakai aplikasi apa pun.
    pub fn microphone(&self) -> bool {
        self.uses.lock().unwrap().iter().any(|u| u.active && u.device == Device::Microphone)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.stop.handle()) };
    }
}

#[derive(Default)]
pub struct Privacy {
    uses: Uses,
    /// Ada selama modulnya dipakai.
    watcher: Option<Arc<Watcher>>,
    /// Pemakaian yang sudah diketahui, supaya notifikasinya hanya untuk yang baru.
    seen: Option<Vec<(String, Device)>>,
}

fn show(uses: &[Use], style: &str, detail: Detail) -> Vec<Element> {
    let active: Vec<&Use> = uses.iter().filter(|u| u.active).collect();
    let on = |device| active.iter().any(|u| u.device == device);
    let (camera, microphone) = (on(Device::Camera), on(Device::Microphone));
    let (glyph, color, title) = match (camera, microphone) {
        (true, true) => (Device::Camera.glyph(), GREEN, "Mik & kamera"),
        (true, false) => (Device::Camera.glyph(), GREEN, "Kamera"),
        (false, true) => (Device::Microphone.glyph(), GREEN, "Mikrofon"),
        _ => (glyph("privacy"), CALM, "Privat"),
    };
    let mut names: Vec<&str> = active.iter().map(|u| u.app.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    let caption = match names.as_slice() {
        [] => "Tidak dipakai".into(),
        [name] => name.to_string(),
        [name, rest @ ..] => format!("{name} +{}", rest.len()),
    };
    let badge = || Element::Mark { mark: Mark::Badge { glyph, color: Some(color) }, action: 0 };
    let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: 0 };
    match (style, detail) {
        // Gaya bawaannya mencolok, karena memang untuk dilihat.
        ("lencana", Detail::Full) => vec![badge(), info(title, &caption)],
        ("lencana", _) => vec![badge()],
        ("kartu", Detail::Mini) => vec![Element::Back { tint: None }, Element::Icon { glyph, action: 0 }],
        ("ikon", Detail::Mini) => vec![Element::Icon { glyph, action: 0 }],
        ("besar", Detail::Full) => vec![Element::Big { text: title.into(), widest: "", action: 0 }, info(&caption, "")],
        ("besar", Detail::Compact) => vec![Element::Big { text: title.into(), widest: "", action: 0 }],
        ("besar", Detail::Mini) => vec![badge()],
        _ => compose(style, detail, Reading { glyph, color: Some(color), value: title, short: title, widest: "", caption: &caption, action: 0 }),
    }
}

const STYLES: &[Style] = &[TEXT_STYLES[1], TEXT_STYLES[0], TEXT_STYLES[2], ("besar", "Huruf besar")];

impl Privacy {
    fn start(&mut self) {
        self.watcher = Watcher::shared();
        if let Some(watcher) = &self.watcher {
            self.uses = watcher.uses.clone();
        }
    }

    /// Yang baru mulai memakai sejak pemeriksaan sebelumnya.
    fn newcomers(&mut self) -> Vec<(String, Device)> {
        let uses = self.uses.lock().unwrap();
        let active: Vec<_> = uses.iter().filter(|u| u.active).map(|u| (u.app.clone(), u.device)).collect();
        if uses.is_empty() {
            return Vec::new();
        }
        let before = self.seen.replace(active.clone());
        // Yang sudah berjalan saat Sekilas menyala bukan kabar baru.
        before.map_or(Vec::new(), |before| active.into_iter().filter(|u| !before.contains(u)).collect())
    }
}

impl Module for Privacy {
    fn id(&self) -> &'static str {
        "privacy"
    }

    fn name(&self) -> &'static str {
        "Mikrofon & kamera"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let uses = self.uses.lock().unwrap();
        if !cfg.privacy.always && !uses.iter().any(|u| u.active) {
            return Vec::new();
        }
        show(&uses, self.style(cfg), detail)
    }

    fn example(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let uses = [Use { app: "Zoom".into(), device: Device::Microphone, active: true, since: 0 }];
        show(&uses, self.style(cfg), detail)
    }

    fn resting(&self, _cfg: &Config) -> bool {
        !self.uses.lock().unwrap().iter().any(|u| u.active)
    }

    fn headline(&self, _cfg: &Config) -> Option<String> {
        let uses = self.uses.lock().unwrap();
        uses.iter().find(|u| u.active).map(|u| format!("{} dipakai {}", u.device.name(), u.app))
    }

    fn rank(&self, cfg: &Config) -> u8 {
        if self.resting(cfg) { 0 } else { 75 }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if !cfg.runs(self.id()) {
            if self.watcher.take().is_some() {
                self.uses = Uses::default();
                self.seen = None;
            }
            return None;
        }
        if self.watcher.is_none() {
            self.start();
        }
        let (app, device) = self.newcomers().into_iter().next()?;
        cfg.privacy.notify.then(|| Notice {
            title: format!("{} dipakai {app}", device.name()),
            body: "Klik untuk melihat siapa saja yang memakainya.".into(),
            silent: true,
        })
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(PrivacyPanel::new(self.uses.clone())))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Tampil juga saat tidak dipakai", ALWAYS, cfg.privacy.always),
            MenuEntry::new("", "Ingatkan saat mulai dipakai", NOTIFY, cfg.privacy.notify),
            MenuEntry::action("", '\u{E72E}', "Izin mikrofon Windows", PERMISSIONS),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            ALWAYS => cfg.privacy.always = !cfg.privacy.always,
            NOTIFY => cfg.privacy.notify = !cfg.privacy.notify,
            _ => platform::open("ms-settings:privacy-microphone", ""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(app: &str, device: Device, active: bool) -> Use {
        Use { app: app.into(), device, active, since: 0 }
    }

    #[test]
    fn names_and_times_are_readable() {
        assert_eq!(package_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"), "Windows Camera");
        assert_eq!(package_name("Spotify_zpdnekdrzrea0"), "Spotify");
        // 1 Januari 1970 dan satu hari sesudahnya.
        assert_eq!([116_444_736_000_000_000, 116_445_600_000_000_000].map(minutes), [0, 1440]);
    }

    #[test]
    fn only_new_users_are_announced() {
        let mut privacy = Privacy::default();
        let set = |p: &Privacy, uses: &[Use]| *p.uses.lock().unwrap() = uses.to_vec();
        assert!(privacy.newcomers().is_empty());
        let (zoom, chrome) = (user("Zoom", Device::Microphone, true), user("Chrome", Device::Camera, true));
        set(&privacy, &[zoom.clone()]);
        assert!(privacy.newcomers().is_empty());
        set(&privacy, &[chrome.clone(), zoom.clone()]);
        assert_eq!(privacy.newcomers(), [("Chrome".to_string(), Device::Camera)]);
        assert!(privacy.newcomers().is_empty());
        let text = show(&[chrome, zoom], "lencana", Detail::Full);
        assert!(matches!(&text[1], Element::Info { top, bottom, .. } if top == "Mik & kamera" && bottom == "Chrome +1"), "{text:?}");
    }

    /// Kunci tiruan di registry pengguna: dari dipakai, dilepas, sampai aplikasinya mati.
    #[test]
    fn the_registry_tells_who_is_listening() {
        let path = format!("Software\\Sekilas-uji-{}", std::process::id());
        let set = |child: &str, name: PCWSTR, value: u64| unsafe {
            let key = HSTRING::from(format!("{path}\\{child}"));
            assert!(RegSetKeyValueW(HKEY_CURRENT_USER, &key, name, REG_QWORD.0, Some((&raw const value).cast()), 8) == ERROR_SUCCESS);
        };
        let (start, stop) = (w!("LastUsedTimeStart"), w!("LastUsedTimeStop"));
        let own = "NonPackaged\\C:#Program Files#Uji#zoom.exe";
        for child in [own, "NonPackaged\\C:#lama#mati.exe", "Microsoft.WindowsCamera_x"] {
            set(child, start, 116_444_736_000_000_000);
            set(child, stop, 0);
        }
        let root = Key::open(HKEY_CURRENT_USER, &path).unwrap();
        let active = || {
            let mut apps: Vec<_> = read(Device::Camera, &root, &|name| name == "zoom").into_iter().filter(|u| u.active).map(|u| u.app).collect();
            apps.sort();
            apps
        };
        assert_eq!(active(), ["Windows Camera", "Zoom"]);
        let event = unsafe { CreateEventW(None, false, false, None) }.unwrap();
        assert!(root.watch(event));
        assert!(unsafe { WaitForMultipleObjects(&[event], false, 0) } != WAIT_EVENT(0));
        set(own, stop, 116_444_736_600_000_000);
        assert!(unsafe { WaitForMultipleObjects(&[event], false, 2000) } == WAIT_EVENT(0));
        assert_eq!(active(), ["Windows Camera"]);
        unsafe {
            let _ = CloseHandle(event);
            assert!(RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&path)) == ERROR_SUCCESS);
        }
    }
}
