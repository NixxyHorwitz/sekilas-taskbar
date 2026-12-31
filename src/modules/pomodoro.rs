//! Timer Pomodoro: fokus, istirahat pendek, dan istirahat panjang tiap beberapa ronde.

use super::{Clicked, Detail, Element, MenuEntry, Module, Notice, Style, Timer};
use crate::config::{Config, PomodoroConfig, TimerStyle, parse_color};
use crate::sound::{self, Event};
use crate::store::History;
use std::time::{Duration, Instant};

const TOGGLE: u32 = 0;
const SKIP: u32 = 1;
const RESET: u32 = 2;
const AUTO_START: u32 = 3;
const SOUND: u32 = 4;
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

#[derive(Default)]
pub struct Pomodoro {
    phase: Phase,
    /// Sesi fokus yang sudah selesai dalam siklus ini.
    done: u32,
    /// Waktu yang terkumpul sebelum jeda terakhir.
    banked: Duration,
    started: Option<Instant>,
}

impl Pomodoro {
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
            Some(started) => self.banked += started.elapsed(),
            None => self.started = Some(Instant::now()),
        }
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
        self.banked = Duration::ZERO;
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
        "pomodoro"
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
            phase: if self.phase == Phase::Focus { "Fokus" } else { "Rehat" },
            // Per detik saja, supaya tidak digambar ulang tanpa perubahan yang terlihat.
            level: secs as f32 / self.total(cfg).as_secs_f32(),
            rounds: cfg.rounds,
            done: self.done.min(cfg.rounds),
            running,
            color,
            action: TOGGLE,
        })]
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
        if self.started.is_none() || !self.remaining(cfg).is_zero() {
            return None;
        }
        if self.phase == Phase::Focus {
            record_focus(cfg.focus_minutes);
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

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        self.toggle();
        Clicked::Done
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
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            TOGGLE => self.toggle(),
            SKIP => self.advance(&cfg.pomodoro, self.started.is_some()),
            RESET => *self = Self::default(),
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
