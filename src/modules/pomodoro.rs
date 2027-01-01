//! Timer Pomodoro: fokus, istirahat pendek, dan istirahat panjang tiap beberapa ronde.

use super::{Clicked, Detail, Element, MenuEntry, Module, Notice, Style, Timer};
use crate::config::{Config, PomodoroConfig, TimerStyle, parse_color};
use crate::desk::{self, Desk, long_span};
use crate::popup::Panel;
use crate::popup::pomodoro::PomodoroPanel;
use crate::sound::{self, Event};
use crate::store::History;
#[cfg(not(test))]
use crate::store::Notebook;
use std::time::{Duration, Instant};

pub const ID: &str = "pomodoro";
pub const TOGGLE: u32 = 0;
pub const SKIP: u32 = 1;
pub const RESET: u32 = 2;
/// Waktu pergi tadi ternyata tetap bekerja.
pub const COUNT: u32 = 5;
/// Waktu pergi tadi memang bukan kerja.
pub const DISMISS: u32 = 6;
const AUTO_START: u32 = 3;
const SOUND: u32 = 4;
const IDLE_CHECK: u32 = 7;
const HOVER: u32 = 8;
/// Id menu di atas ini berarti "durasi fokus = id - FOCUS_BASE menit".
const FOCUS_BASE: u32 = 1000;

const PLAY: char = '\u{E768}';
const PAUSE: char = '\u{E769}';
const STOPWATCH: char = '\u{E916}';
const COFFEE: char = '\u{EC32}';

const CORAL: u32 = 0xFF7A5C;
const GREEN: u32 = 0x4CBF6B;

/// Dengan urutan yang sama seperti [`STYLES`].
pub const KINDS: [TimerStyle; 6] =
    [TimerStyle::Pill, TimerStyle::Dial, TimerStyle::Tomato, TimerStyle::Blocks, TimerStyle::Flip, TimerStyle::Plain];
pub const STYLES: &[Style] = &[
    ("kapsul", "Kapsul"),
    ("putar", "Timer putar"),
    ("tomat", "Tomat"),
    ("balok", "Balok"),
    ("lipat", "Jam lipat"),
    ("polos", "Polos"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Focus,
    ShortBreak,
    LongBreak,
}

/// Timer yang dijeda karena pengguna pergi.
#[derive(Clone, Copy)]
enum Away {
    /// Belum kembali, sejak saat ini.
    Since(Instant),
    /// Sudah kembali setelah selama ini.
    Back(Duration),
}

/// Denyut yang terlambat lebih dari ini berarti laptopnya tidur.
const ASLEEP: Duration = Duration::from_secs(30);
/// Alasan untuk tetap menghitung diperiksa lagi setelah sekian lama.
const EXCUSE: Duration = Duration::from_secs(10);
/// Waktu fokus ditulis ke tugasnya tiap sekian detik.
const SAVE_EVERY: i64 = 60;

#[derive(Default)]
pub struct Pomodoro {
    phase: Phase,
    /// Sesi fokus yang sudah selesai dalam siklus ini.
    done: u32,
    /// Waktu yang terkumpul sebelum jeda terakhir.
    banked: Duration,
    started: Option<Instant>,
    desk: Desk,
    /// Denyut sebelumnya.
    seen: Option<Instant>,
    away: Option<Away>,
    /// Kapan pengguna yang diam terakhir dimaklumi, karena menonton atau rapat.
    excused: Option<Instant>,
    /// Waktu fokus yang belum ditulis ke tugasnya, dalam milidetik.
    unsaved: i64,
}

impl Pomodoro {
    pub fn new(desk: Desk) -> Self {
        Self { desk, ..Self::default() }
    }

    /// Menambah waktu fokus yang dilihat modul lain dan tugas yang sedang dipilih.
    fn credit(&mut self, milliseconds: i64) {
        self.unsaved += milliseconds;
    }

    /// Menulis waktu fokus yang sudah pasti.
    fn save(&mut self, rounds: u32) {
        let seconds = self.unsaved / 1000;
        if seconds == 0 && rounds == 0 {
            return;
        }
        self.unsaved -= seconds * 1000;
        let mut bench = self.desk.lock().unwrap();
        (bench.focused, bench.rounds) = (bench.focused + seconds, bench.rounds + rounds);
        drop(bench);
        // Menulis file bisa lambat, sedangkan thread ini tersambung ke taskbar.
        #[cfg(not(test))]
        std::thread::spawn(move || Notebook::edit(|book| book.credit(seconds, rounds)));
    }

    /// Menjeda timer dan membuang `lost`, yaitu waktu sejak sentuhan terakhir.
    fn leave(&mut self, now: Instant, lost: Duration) {
        let ran = self.started.take().map_or(Duration::ZERO, |s| now.duration_since(s));
        self.banked = (self.banked + ran).saturating_sub(lost);
        self.credit(-(lost.as_millis() as i64));
        self.away = Some(Away::Since(now.checked_sub(lost).unwrap_or(now)));
    }

    /// Memeriksa apakah pengguna masih ada. `excuse` hanya ditanya kalau sudah lama diam.
    fn watch(&mut self, now: Instant, idle: Duration, excuse: &dyn Fn() -> bool, cfg: &PomodoroConfig) -> Option<Notice> {
        let gap = self.seen.replace(now).map_or(Duration::ZERO, |seen| now.duration_since(seen));
        let running = self.started.is_some() && self.phase == Phase::Focus;
        if running {
            self.credit(gap.as_millis() as i64);
        }
        let limit = Duration::from_secs(u64::from(cfg.idle_minutes) * 60);
        if running && cfg.idle_check {
            let excused = self.excused.is_some_and(|at| now.duration_since(at) < EXCUSE);
            if gap > ASLEEP {
                self.leave(now, gap.max(idle));
            } else if idle >= limit && !excused {
                if excuse() {
                    self.excused = Some(now);
                } else {
                    self.leave(now, idle);
                    let body = format!("Mouse dan keyboard diam {}. Waktu diamnya tidak dihitung.", long_span(limit.as_secs()));
                    return Some(Notice { title: "Pomodoro dijeda".into(), body, silent: true });
                }
            }
        }
        if let Some(Away::Since(left)) = self.away
            && idle < Duration::from_secs(3)
        {
            let gone = now.duration_since(left);
            self.away = Some(Away::Back(gone));
            let next = if cfg.resume {
                self.started = Some(now);
                "Timernya lanjut lagi. Klik di sini kalau tadi tetap kerja."
            } else {
                "Timernya masih dijeda. Klik di sini untuk memilih."
            };
            return Some(Notice { title: format!("Kamu pergi {}", long_span(gone.as_secs())), body: next.into(), silent: true });
        }
        if running && self.unsaved >= SAVE_EVERY * 1000 && idle < Duration::from_secs(10) {
            self.save(0);
        }
        None
    }

    /// Memberi tahu modul lain apa yang sedang berjalan.
    fn tell(&mut self) {
        let mut bench = self.desk.lock().unwrap();
        if std::mem::take(&mut bench.begin) && self.started.is_none() && self.phase == Phase::Focus {
            (self.started, self.away) = (Some(Instant::now()), None);
        }
        bench.focusing = self.started.is_some() && self.phase == Phase::Focus;
        bench.away = match self.away {
            Some(Away::Back(gone)) => Some(gone),
            _ => None,
        };
    }

    fn total(&self, cfg: &PomodoroConfig) -> Duration {
        let minutes = match self.phase {
            Phase::Focus => cfg.focus_minutes,
            Phase::ShortBreak => cfg.short_break_minutes,
            Phase::LongBreak => cfg.long_break_minutes,
        };
        Duration::from_secs(u64::from(minutes) * 60)
    }

    fn remaining(&self, cfg: &PomodoroConfig) -> Duration {
        let elapsed = self.banked + self.started.map_or(Duration::ZERO, |s| s.elapsed());
        self.total(cfg).saturating_sub(elapsed)
    }

    fn toggle(&mut self) {
        match self.started.take() {
            Some(started) => {
                self.banked += started.elapsed();
                self.save(0);
            }
            None => (self.started, self.away) = (Some(Instant::now()), None),
        }
    }

    /// Menjalankan salah satu tombolnya, dari taskbar, menu, atau pop-up.
    fn press(&mut self, action: u32, cfg: &PomodoroConfig) {
        match action {
            SKIP => {
                self.save(0);
                self.advance(cfg, self.started.is_some());
            }
            RESET => {
                self.save(0);
                *self = Self::new(self.desk.clone());
            }
            COUNT => {
                if let Some(Away::Back(gone)) = self.away.take() {
                    self.banked = (self.banked + gone).min(self.total(cfg));
                    self.credit(gone.as_millis() as i64);
                    self.started = self.started.or(Some(Instant::now()));
                }
            }
            DISMISS => self.away = None,
            _ => self.toggle(),
        }
        self.tell();
    }

    fn advance(&mut self, cfg: &PomodoroConfig, run: bool) {
        self.phase = match self.phase {
            Phase::Focus => {
                self.done += 1;
                if self.done >= cfg.rounds { Phase::LongBreak } else { Phase::ShortBreak }
            }
            Phase::ShortBreak => Phase::Focus,
            Phase::LongBreak => {
                self.done = 0;
                Phase::Focus
            }
        };
        (self.banked, self.away) = (Duration::ZERO, None);
        self.started = run.then(Instant::now);
    }
}

#[cfg(not(test))]
fn record_focus(minutes: u32) {
    // Menulis file bisa lambat, sedangkan thread ini tersambung ke taskbar.
    std::thread::spawn(move || History::add_focus(minutes));
}

#[cfg(not(test))]
fn ring(cfg: &PomodoroConfig, event: Event) {
    sound::play(cfg, event);
}

#[cfg(test)]
fn ring(_cfg: &PomodoroConfig, _event: Event) {
    let _ = sound::play;
}

#[cfg(test)]
fn record_focus(_minutes: u32) {
    let _ = History::add_focus;
}

impl Module for Pomodoro {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Pomodoro"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let cfg = &cfg.pomodoro;
        let left = self.remaining(cfg);
        // Dibulatkan ke atas supaya timer baru terbaca 25:00, bukan 24:59.
        let secs = left.as_millis().div_ceil(1000);
        let (glyph, color) = match self.phase {
            Phase::Focus => (STOPWATCH, parse_color(&cfg.focus_color).unwrap_or(CORAL)),
            _ => (COFFEE, parse_color(&cfg.break_color).unwrap_or(GREEN)),
        };
        let running = self.started.is_some();
        vec![Element::Timer(Timer {
            style: cfg.style,
            detail,
            glyph: if running { glyph } else { PLAY },
            hover_glyph: if running { PAUSE } else { PLAY },
            time: format!("{:02}:{:02}", secs / 60, secs % 60),
            short: if secs > 59 { secs.div_ceil(60).to_string() } else { format!(":{secs:02}") },
            phase: match (self.phase, self.away) {
                (Phase::Focus, Some(Away::Since(_))) => "Diam",
                (Phase::Focus, _) => "Fokus",
                _ => "Rehat",
            },
            // Per detik saja, supaya tidak digambar ulang tanpa perubahan yang terlihat.
            level: secs as f32 / self.total(cfg).as_secs_f32(),
            rounds: cfg.rounds,
            done: self.done.min(cfg.rounds),
            running,
            color,
            action: TOGGLE,
        })]
    }

    fn rank(&self, cfg: &Config) -> u8 {
        match (self.away.is_some(), self.started.is_some(), self.resting(cfg)) {
            (true, ..) => 62,
            (_, true, _) => 60,
            (.., false) => 17,
            _ => 0,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn style(&self, cfg: &Config) -> &'static str {
        STYLES[KINDS.iter().position(|k| *k == cfg.pomodoro.style).unwrap_or(0)].0
    }

    fn set_style(&self, key: &str, cfg: &mut Config) {
        if let Some(at) = STYLES.iter().position(|s| s.0 == key) {
            cfg.pomodoro.style = KINDS[at];
        }
    }

    fn resting(&self, _cfg: &Config) -> bool {
        self.started.is_none() && self.banked.is_zero() && self.done == 0
    }

    fn headline(&self, cfg: &Config) -> Option<String> {
        let phase = if self.phase == Phase::Focus { "Fokus" } else { "Rehat" };
        let secs = self.started.and(Some(self.remaining(&cfg.pomodoro).as_millis().div_ceil(1000)))?;
        Some(format!("{phase} {:02}:{:02}", secs / 60, secs % 60))
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        let cfg = &cfg.pomodoro;
        // Selama timernya diam, tidak ada yang perlu dibaca.
        if self.started.is_some() || self.away.is_some() {
            let excuse = || cfg.allow_video && desk::watching() || cfg.allow_meeting && desk::meeting();
            // Hasil tes tidak boleh tergantung pada siapa yang sedang memakai komputernya.
            let idle = if cfg.idle_check && !cfg!(test) { desk::idle() } else { Duration::ZERO };
            let notice = self.watch(Instant::now(), idle, &excuse, cfg);
            self.tell();
            if notice.is_some() {
                return notice;
            }
        } else {
            self.seen = None;
            self.tell();
        }
        if self.started.is_none() || !self.remaining(cfg).is_zero() {
            return None;
        }
        if self.phase == Phase::Focus {
            record_focus(cfg.focus_minutes);
            self.save(1);
        }
        self.advance(cfg, cfg.auto_start);
        let minutes = self.total(cfg).as_secs() / 60;
        let (title, body) = match self.phase {
            Phase::Focus => ("Waktunya fokus", format!("Sesi {} menit berikutnya.", minutes)),
            Phase::ShortBreak => ("Sesi fokus selesai", format!("Istirahat {} menit dulu.", minutes)),
            Phase::LongBreak => ("Semua ronde selesai", format!("Istirahat panjang {} menit.", minutes)),
        };
        if cfg.sound {
            ring(cfg, if self.phase == Phase::Focus { Event::Focus } else { Event::Break });
        }
        Some(Notice { title: title.into(), body, silent: cfg.sound })
    }

    fn click(&mut self, action: u32, cfg: &Config) -> Clicked {
        self.press(action, &cfg.pomodoro);
        Clicked::Done
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(PomodoroPanel::new(self.desk.clone(), cfg)))
    }

    fn popup_on_hover(&self, _action: u32, cfg: &Config) -> bool {
        cfg.pomodoro.open_on_hover
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let cfg = &cfg.pomodoro;
        let mut items = vec![
            if self.started.is_some() {
                MenuEntry::action("", '\u{E769}', "Jeda", TOGGLE)
            } else {
                MenuEntry::action("", '\u{E768}', "Mulai", TOGGLE)
            },
            MenuEntry::action("", '\u{E893}', "Lewati", SKIP),
            MenuEntry::action("", '\u{E72C}', "Ulang", RESET),
        ];
        for minutes in [15, 25, 45, 60] {
            items.push(MenuEntry::new("Lama fokus (menit)", minutes.to_string(), FOCUS_BASE + minutes, cfg.focus_minutes == minutes));
        }
        items.push(MenuEntry::new("", "Lanjut fase otomatis", AUTO_START, cfg.auto_start));
        items.push(MenuEntry::new("", "Bunyi saat berganti fase", SOUND, cfg.sound));
        items.push(MenuEntry::new("", "Jeda kalau tidak ada aktivitas", IDLE_CHECK, cfg.idle_check));
        items.push(MenuEntry::new("", "Buka rincian saat mouse diarahkan", HOVER, cfg.open_on_hover));
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            TOGGLE | SKIP | RESET => self.press(id, &cfg.pomodoro),
            IDLE_CHECK => cfg.pomodoro.idle_check = !cfg.pomodoro.idle_check,
            HOVER => cfg.pomodoro.open_on_hover = !cfg.pomodoro.open_on_hover,
            SOUND => cfg.pomodoro.sound = !cfg.pomodoro.sound,
            AUTO_START => cfg.pomodoro.auto_start = !cfg.pomodoro.auto_start,
            id if id > FOCUS_BASE => cfg.pomodoro.focus_minutes = id - FOCUS_BASE,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finish_phase(p: &mut Pomodoro, cfg: &Config) -> Option<Notice> {
        p.banked = p.total(&cfg.pomodoro);
        p.tick(cfg)
    }

    #[test]
    fn paused_timer_never_finishes() {
        let cfg = Config::default();
        let mut p = Pomodoro::default();
        assert!(finish_phase(&mut p, &cfg).is_none());
        assert_eq!(p.phase, Phase::Focus);
    }

    #[test]
    fn long_break_comes_after_the_last_round() {
        let mut cfg = Config::default();
        cfg.pomodoro.rounds = 2;
        let mut p = Pomodoro::default();
        p.click(TOGGLE, &cfg);
        let mut phases = Vec::new();
        for _ in 0..5 {
            assert!(finish_phase(&mut p, &cfg).is_some());
            phases.push(p.phase);
        }
        use Phase::*;
        assert_eq!(phases, [ShortBreak, Focus, LongBreak, Focus, ShortBreak]);
    }

    #[test]
    fn without_auto_start_the_next_phase_waits() {
        let mut cfg = Config::default();
        cfg.pomodoro.auto_start = false;
        let mut p = Pomodoro::default();
        p.click(TOGGLE, &cfg);
        assert!(finish_phase(&mut p, &cfg).is_some());
        assert!(p.started.is_none());
        assert_eq!(p.remaining(&cfg.pomodoro), Duration::from_secs(5 * 60));
    }

    const MINUTE: Duration = Duration::from_secs(60);

    /// Menjalankan `minutes` menit, sedenyut tiap sepuluh detik, dengan `idle` di tiap denyut.
    fn run(p: &mut Pomodoro, now: &mut Instant, minutes: u32, excused: bool, idle: impl Fn(Duration) -> Duration) -> Vec<String> {
        let (cfg, start) = (Config::default().pomodoro, *now);
        let mut titles = Vec::new();
        for _ in 0..minutes * 6 {
            *now += Duration::from_secs(10);
            titles.extend(p.watch(*now, idle(*now - start), &|| excused, &cfg).map(|n| n.title));
        }
        titles
    }

    #[test]
    fn leaving_the_laptop_pauses_the_timer() {
        let cfg = Config::default().pomodoro;
        let start = Instant::now();
        let mut now = start;
        let mut p = Pomodoro { started: Some(now), seen: Some(now), ..Default::default() };
        assert!(run(&mut p, &mut now, 10, false, |_| Duration::ZERO).is_empty());
        // Pergi 12 menit: dijeda di menit ke-5, dan kelima menit itu tidak dihitung.
        assert_eq!(run(&mut p, &mut now, 12, false, |gone| gone), ["Pomodoro dijeda"]);
        assert!(p.started.is_none());
        assert_eq!(p.banked, 10 * MINUTE);
        assert_eq!(run(&mut p, &mut now, 1, false, |_| Duration::ZERO), ["Kamu pergi 12 menit"]);
        assert!(p.started.is_some() && p.desk.lock().unwrap().focused <= 600 + 60);
        p.tell();
        assert_eq!(p.desk.lock().unwrap().away.map(|a| a.as_secs() / 60), Some(12));
        // Ternyata tadi tetap kerja.
        p.press(COUNT, &cfg);
        assert!(p.banked >= 22 * MINUTE && p.away.is_none());
    }

    #[test]
    fn videos_and_meetings_still_count() {
        let mut now = Instant::now();
        let mut p = Pomodoro { started: Some(now), seen: Some(now), ..Default::default() };
        assert!(run(&mut p, &mut now, 20, true, |gone| gone).is_empty() && p.started.is_some());
    }

    #[test]
    fn a_sleeping_laptop_is_not_focus() {
        let cfg = Config::default().pomodoro;
        let now = Instant::now();
        let mut p = Pomodoro { started: Some(now), seen: Some(now + MINUTE), ..Default::default() };
        // Tombol yang membangunkan laptop membuat diamnya nol, tapi denyutnya telat dua jam.
        let notice = p.watch(now + 121 * MINUTE, Duration::ZERO, &|| false, &cfg);
        assert_eq!(notice.map(|n| n.title).as_deref(), Some("Kamu pergi 2 jam"));
        assert_eq!(p.banked, MINUTE);
    }

    #[test]
    fn pausing_keeps_elapsed_time() {
        let cfg = Config::default();
        let mut p = Pomodoro { banked: Duration::from_secs(60), ..Default::default() };
        p.toggle();
        p.toggle();
        let left = p.remaining(&cfg.pomodoro);
        assert!(left <= Duration::from_secs(24 * 60) && left > Duration::from_secs(24 * 60 - 1));
    }
}
