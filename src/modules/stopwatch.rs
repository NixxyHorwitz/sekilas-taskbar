//! Stopwatch dengan tombol mulai, jeda, dan ulang.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Reading, Style, TEXT_STYLES, compose};
use crate::config::Config;
use std::time::{Duration, Instant};

const TOGGLE: u32 = 0;
const RESET: u32 = 1;

const STYLES: &[Style] = &[TEXT_STYLES[0], ("cincin", "Cincin detik"), ("flip", "Jam lipat"), TEXT_STYLES[1], TEXT_STYLES[2], TEXT_STYLES[3]];

#[derive(Default)]
pub struct Stopwatch {
    banked: Duration,
    started: Option<Instant>,
}

fn text(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

/// Maksimal empat huruf: "42s", "17m", "3j".
fn short(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        _ => format!("{}j", secs / 3600),
    }
}

impl Stopwatch {
    fn elapsed(&self) -> Duration {
        self.banked + self.started.map_or(Duration::ZERO, |s| s.elapsed())
    }

    fn toggle(&mut self) {
        match self.started.take() {
            Some(started) => self.banked += started.elapsed(),
            None => self.started = Some(Instant::now()),
        }
    }
}

impl Module for Stopwatch {
    fn id(&self) -> &'static str {
        "stopwatch"
    }

    fn name(&self) -> &'static str {
        "Stopwatch"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let secs = self.elapsed().as_secs();
        let (value, running) = (text(secs), self.started.is_some());
        let caption = if running { "Berjalan" } else if secs > 0 { "Dijeda" } else { "Stopwatch" };
        let widest = if secs >= 3600 { "0:00:00" } else { "00:00" };
        let info = |bottom: &str| Element::Info { glyph: None, top: value.clone(), bottom: bottom.into(), widest, action: TOGGLE };
        let ring = || Element::Mark {
            mark: Mark::Ring {
                level: (secs % 60) as f32 / 60.0,
                text: String::new(),
                glyph: Some(if running { '\u{E769}' } else { '\u{E768}' }),
                color: None,
            },
            action: TOGGLE,
        };
        let mut elements = match (self.style(cfg), detail) {
            ("cincin", Detail::Full) => vec![ring(), info(caption)],
            ("cincin", Detail::Compact) => vec![ring(), info("")],
            ("cincin", Detail::Mini) => vec![ring()],
            ("flip", Detail::Full | Detail::Compact) => {
                let parts = if secs >= 3600 { [secs / 3600, secs / 60 % 60] } else { [secs / 60, secs % 60] };
                vec![Element::Mark { mark: Mark::Flip(parts.map(|n| format!("{n:02}")).to_vec()), action: TOGGLE }]
            }
            (style, _) => compose(style, detail, Reading {
                glyph: '\u{E916}',
                color: None,
                value: &value,
                short: &short(secs),
                widest,
                caption,
                action: TOGGLE,
            }),
        };
        if detail == Detail::Full {
            elements.push(Element::Button { glyph: if running { '\u{E769}' } else { '\u{E768}' }, on: true, action: TOGGLE });
            if secs > 0 {
                elements.push(Element::Button { glyph: '\u{E72C}', on: true, action: RESET });
            }
        }
        elements
    }

    fn rank(&self, cfg: &Config) -> u8 {
        match (self.started.is_some(), self.resting(cfg)) {
            (true, _) => 55,
            (_, false) => 16,
            _ => 0,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn resting(&self, _cfg: &Config) -> bool {
        self.started.is_none() && self.banked.is_zero()
    }

    fn headline(&self, _cfg: &Config) -> Option<String> {
        self.started.map(|_| format!("Stopwatch {}", text(self.elapsed().as_secs())))
    }

    fn click(&mut self, action: u32, _cfg: &Config) -> Clicked {
        if action == RESET {
            *self = Self::default();
        } else {
            self.toggle();
        }
        Clicked::Done
    }

    fn menu(&self, _cfg: &Config) -> Vec<MenuEntry> {
        let (glyph, label) = if self.started.is_some() { ('\u{E769}', "Jeda") } else { ('\u{E768}', "Mulai") };
        vec![MenuEntry::action("", glyph, label, TOGGLE), MenuEntry::action("", '\u{E72C}', "Ulang dari nol", RESET)]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        self.click(id, cfg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_while_running() {
        let cfg = Config::default();
        let mut watch = Stopwatch { banked: Duration::from_secs(3725), started: None };
        assert_eq!((text(3725), short(3725), short(59), text(65)), ("1:02:05".into(), "1j".into(), "59s".into(), "01:05".into()));
        watch.click(TOGGLE, &cfg);
        assert!(watch.headline(&cfg).is_some());
        watch.click(TOGGLE, &cfg);
        assert!(watch.elapsed() >= Duration::from_secs(3725) && !watch.resting(&cfg));
        watch.click(RESET, &cfg);
        assert!(watch.resting(&cfg));
    }
}
