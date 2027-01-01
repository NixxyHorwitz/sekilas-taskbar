//! Mode Kerja di taskbar, dan penjaga fokus yang meminimalkan aplikasi pengganggu.

use super::{Clicked, Detail, Element, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose, glyph};
use crate::config::{Config, WorkConfig, data_file};
use crate::desk::{Desk, span};
use crate::modules::guard::friendly;
use crate::platform;
use crate::popup::Panel;
use crate::popup::work::WorkPanel;
use crate::store::today;
use crate::work::recorder::{Live, Recorder};
use crate::work::{FOLDER, Session, journal};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const ID: &str = "work";
pub const TOGGLE: u32 = 1;
/// Mengizinkan aplikasi yang baru diminimalkan untuk sementara.
pub const ALLOW: u32 = 2;
const WITH_POMODORO: u32 = 3;
const START_TIMER: u32 = 4;
const BLOCK: u32 = 5;
const GREEN: u32 = 0x1F9D72;

/// Lama izin sementara.
pub const ALLOWANCE: Duration = Duration::from_secs(300);
/// Aplikasi yang sama tidak diberitahukan lagi dalam waktu ini.
const QUIET: Duration = Duration::from_secs(60);
/// Waktu yang diberikan ke Windows untuk selesai meminimalkan.
const SETTLING: Duration = Duration::from_secs(1);

const STYLES: &[Style] = TEXT_STYLES;

/// Aplikasi yang terakhir diminimalkan, untuk ditawarkan izin di pop-up.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub app: String,
    pub at: Instant,
    pub allowed: bool,
}

pub type Hold = Arc<Mutex<Option<Held>>>;

#[derive(Default)]
pub struct Work {
    desk: Desk,
    live: Live,
    recorder: Option<Recorder>,
    /// Fase fokus yang sudah memulai (atau sengaja tidak memulai) rekaman.
    focusing: bool,
    /// Hari ini dan detik kerja yang sudah tersimpan.
    today: Arc<Mutex<(i64, u32)>>,
    held: Hold,
    /// Jendela yang terakhir dilihat dan nama prosesnya.
    front: (isize, String),
}

/// Apakah jendela ini termasuk pengganggu pilihan pengguna.
fn distracts(cfg: &WorkConfig, app: &str, title: &str) -> bool {
    let title = title.to_lowercase();
    cfg.block_apps.iter().any(|name| name.eq_ignore_ascii_case(app))
        || cfg.block_words.iter().map(|w| w.trim().to_lowercase()).any(|word| !word.is_empty() && title.contains(&word))
}

/// Pilihan yang akan ditampilkan di taskbar.
fn show(session: Option<&Session>, earlier: u32, style: &str, detail: Detail) -> Vec<Element> {
    let (value, caption, color) = match session {
        Some(session) => {
            let app = session.line.last().map_or("", |l| &l.0);
            let caption = if app.is_empty() { "Mode Kerja".into() } else { app.to_string() };
            (span(session.active.into()), caption, Some(GREEN))
        }
        None if earlier >= 60 => ("Mode Kerja".into(), format!("Hari ini {}", span(earlier.into())), None),
        None => ("Mode Kerja".to_string(), "Klik untuk mulai".into(), None),
    };
    let minutes = session.map_or(earlier, |s| s.active) / 60;
    let short = match (minutes / 60, minutes % 60) {
        (0, 0) => "Kerja".into(),
        (0, m) => format!("{m}m"),
        (h, m) => format!("{h}:{m:02}"),
    };
    let value = if session.is_none() && detail != Detail::Full { short.clone() } else { value };
    let caption = match detail {
        Detail::Full => caption,
        _ if minutes == 0 => "mulai".into(),
        _ => "kerja".into(),
    };
    if (style, detail) == ("ikon", Detail::Mini) && minutes == 0 {
        return vec![Element::Icon { glyph: glyph(ID), action: 0 }];
    }
    compose(style, detail, Reading { glyph: glyph(ID), color, value: &value, short: &short, widest: "", caption: &caption, action: 0 })
}

impl Work {
    pub fn new(desk: Desk) -> Self {
        Self { desk, ..Self::default() }
    }

    fn begin(&mut self, cfg: &Config) {
        if self.recorder.is_none() {
            self.recorder = Some(Recorder::start(cfg, self.desk.clone(), self.live.clone(), data_file(FOLDER)));
            self.desk.lock().unwrap().begin = cfg.work.start_timer && cfg.runs("pomodoro");
        }
    }

    fn toggle(&mut self, cfg: &Config) {
        match &self.recorder {
            Some(recorder) => recorder.stop(),
            None => self.begin(cfg),
        }
    }

    /// Menjumlahkan yang sudah tersimpan hari ini, di thread lain.
    fn recount(&self) {
        let today_sum = self.today.clone();
        std::thread::spawn(move || {
            let day = today();
            let seconds = journal::read(&journal::folder(), day).iter().map(|s| s.active).sum();
            *today_sum.lock().unwrap() = (day, seconds);
            platform::wake();
        });
    }

    /// Meminimalkan pengganggu yang sedang di depan.
    fn hold_back(&mut self, cfg: &WorkConfig) -> Option<Notice> {
        let window = unsafe { GetForegroundWindow() };
        if window.is_invalid() {
            return None;
        }
        if self.front.0 != window.0 as isize {
            self.front = (window.0 as isize, platform::app_of(window).unwrap_or_default());
        }
        let app = &self.front.1;
        let title = if cfg.block_words.is_empty() { String::new() } else { platform::title_of(window) };
        if app.eq_ignore_ascii_case("sekilas") || !distracts(cfg, app, &title) || !may_minimise(window) {
            return None;
        }
        let name = friendly(app);
        let mut held = self.held.lock().unwrap();
        let before = held.as_ref().filter(|h| h.app == name);
        if before.is_some_and(|h| h.allowed && h.at.elapsed() < ALLOWANCE) {
            return None;
        }
        // Jendelanya masih bergerak turun, jadi jangan dihitung dua kali.
        if before.is_some_and(|h| !h.allowed && h.at.elapsed() < SETTLING) {
            return None;
        }
        let quiet = before.is_some_and(|h| !h.allowed && h.at.elapsed() < QUIET);
        let _ = unsafe { ShowWindowAsync(GetAncestor(window, GA_ROOTOWNER), SW_MINIMIZE) };
        *held = Some(Held { app: name.clone(), at: Instant::now(), allowed: false });
        self.desk.lock().unwrap().blocked += 1;
        let body = "Kamu lagi fokus. Klik di sini kalau mau diizinkan 5 menit.".into();
        (!quiet).then(|| Notice { title: format!("{name} diminimalkan"), body, silent: true })
    }
}

/// Saat diuji, hanya jendela buatan uji yang boleh diminimalkan.
#[cfg(debug_assertions)]
fn may_minimise(window: HWND) -> bool {
    std::env::var("SEKILAS_UJI_TEMPEL").is_ok_and(|hwnd| hwnd == (window.0 as isize).to_string())
}

#[cfg(not(debug_assertions))]
fn may_minimise(_window: HWND) -> bool {
    true
}

impl Module for Work {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Mode Kerja"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let live = self.live.lock().unwrap();
        let (day, seconds) = *self.today.lock().unwrap();
        show(live.as_ref(), if day == today() { seconds } else { 0 }, self.style(cfg), detail)
    }

    fn resting(&self, _cfg: &Config) -> bool {
        self.recorder.is_none()
    }

    fn headline(&self, _cfg: &Config) -> Option<String> {
        self.live.lock().unwrap().as_ref().map(|s| format!("Kerja {}", span(s.active.into())))
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        // Jendela pengaturan hanya menampilkan pratinjau.
        if platform::is_settings() || cfg!(test) {
            return None;
        }
        let shown = cfg.runs(ID);
        if let Some(recorder) = &mut self.recorder {
            recorder.configure(cfg);
            if !shown {
                recorder.stop();
            }
            if self.live.lock().unwrap().is_none() {
                self.recorder = None;
                self.recount();
            }
        }
        if shown && self.today.lock().unwrap().0 != today() {
            *self.today.lock().unwrap() = (today(), 0);
            self.recount();
        }
        let focusing = {
            let mut bench = self.desk.lock().unwrap();
            bench.working = self.recorder.is_some();
            bench.focusing
        };
        // Hanya saat fokusnya baru dimulai, jadi rekaman yang dihentikan pengguna tidak menyala lagi.
        if focusing && !self.focusing && shown && cfg.work.with_pomodoro {
            self.begin(cfg);
        }
        self.focusing = focusing;
        if cfg.work.block && (focusing || cfg.work.block_always && self.recorder.is_some()) {
            return self.hold_back(&cfg.work);
        }
        None
    }

    fn click(&mut self, action: u32, cfg: &Config) -> Clicked {
        match action {
            TOGGLE => self.toggle(cfg),
            ALLOW => {
                if let Some(held) = self.held.lock().unwrap().as_mut() {
                    (held.allowed, held.at) = (true, Instant::now());
                }
            }
            _ => return Clicked::OpenPopup,
        }
        Clicked::Done
    }

    fn rank(&self, _cfg: &Config) -> u8 {
        if self.recorder.is_some() { 30 } else { 0 }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(WorkPanel::new(self.live.clone(), self.held.clone())))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let (glyph, label) = if self.recorder.is_some() { ('\u{E71A}', "Selesai kerja") } else { ('\u{E768}', "Mulai kerja") };
        vec![
            MenuEntry::action("", glyph, label, TOGGLE),
            MenuEntry::new("", "Mulai bersama Pomodoro", WITH_POMODORO, cfg.work.with_pomodoro),
            MenuEntry::new("", "Nyalakan Pomodoro saat mulai", START_TIMER, cfg.work.start_timer),
            MenuEntry::new("", "Penjaga fokus", BLOCK, cfg.work.block),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            TOGGLE => self.toggle(cfg),
            WITH_POMODORO => cfg.work.with_pomodoro = !cfg.work.with_pomodoro,
            START_TIMER => cfg.work.start_timer = !cfg.work.start_timer,
            _ => {
                cfg.work.block = !cfg.work.block;
                // Tanpa daftar, penjaganya tidak melakukan apa-apa.
                if cfg.work.block && cfg.work.block_apps.is_empty() && cfg.work.block_words.is_empty() {
                    platform::open_settings(ID);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distractions_match_apps_and_titles() {
        let cfg = WorkConfig { block_apps: vec!["Discord".into()], block_words: vec![" YouTube ".into(), "".into()], ..WorkConfig::default() };
        assert!(distracts(&cfg, "discord", "") && distracts(&cfg, "chrome", "Lagu baru - YouTube - Google Chrome"));
        assert!(!distracts(&cfg, "chrome", "Dokumen") && !distracts(&WorkConfig::default(), "", ""));
    }

    #[test]
    fn the_button_tells_how_long_you_worked() {
        let title = |elements: Vec<Element>| elements.into_iter().find_map(|e| match e {
            Element::Info { top, bottom, .. } => Some((top, bottom)),
            _ => None,
        });
        let session = Session::example(20_820 * 1440);
        assert_eq!(title(show(Some(&session), 0, "ikon", Detail::Full)), Some(("2 j 46 m".into(), "Word".into())));
        assert_eq!(title(show(None, 5400, "ikon", Detail::Full)), Some(("Mode Kerja".into(), "Hari ini 1 j 30 m".into())));
        assert_eq!(title(show(Some(&session), 0, "ikon", Detail::Mini)).unwrap().0, "2:46");
    }
}
