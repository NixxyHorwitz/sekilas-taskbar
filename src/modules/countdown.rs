//! Hitung mundur ke tanggal penting.

use super::{Clicked, Detail, Element, Module};
use crate::config::Config;
use crate::store::{parse_date, today};

pub struct Countdown;

/// Judul panjang dipotong supaya tidak menghabiskan taskbar.
pub fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.into();
    }
    let cut: String = text.chars().take(limit - 1).collect();
    format!("{}…", cut.trim_end())
}

pub fn describe(days: i64) -> String {
    match days {
        0 => "Hari ini!".into(),
        1 => "Besok".into(),
        days if days > 0 => format!("{days} hari lagi"),
        days => format!("{} hari lalu", -days),
    }
}

/// Gaya "H-45".
fn short(days: i64) -> String {
    match days {
        0 => "Hari H".into(),
        days if days > 0 => format!("H-{days}"),
        days => format!("H+{}", -days),
    }
}

impl Module for Countdown {
    fn id(&self) -> &'static str {
        "countdown"
    }

    fn name(&self) -> &'static str {
        "Hitung mundur"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let title = cfg.countdown.title.trim();
        if detail != Detail::Full {
            let Some(day) = parse_date(&cfg.countdown.date) else {
                return vec![Element::Icon { glyph: '\u{E787}', badge: String::new(), action: 0 }];
            };
            let left = short(day - today());
            let (top, bottom) = match detail {
                Detail::Compact if !title.is_empty() => (shorten(title, 10), left),
                Detail::Compact => ("Tersisa".into(), left),
                _ => (left, String::new()),
            };
            return vec![Element::Info { glyph: None, top, bottom, widest: "", action: 0 }];
        }
        let (top, bottom) = match parse_date(&cfg.countdown.date) {
            Some(day) => {
                (if title.is_empty() { "Hitung mundur".into() } else { shorten(title, 20) }, describe(day - today()))
            }
            None => ("Hitung mundur".into(), "Klik, pilih tanggal".into()),
        };
        vec![Element::Info { glyph: Some('\u{E787}'), top, bottom, widest: "", action: 0 }]
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenSettings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wording_follows_the_distance() {
        assert_eq!([-3, 0, 1, 45].map(describe), ["3 hari lalu", "Hari ini!", "Besok", "45 hari lagi"]);
        assert_eq!([-3, 0, 45].map(short), ["H+3", "Hari H", "H-45"]);
        assert_eq!(shorten("Lebaran", 7), "Lebaran");
        assert_eq!(shorten("Ujian akhir semester", 8), "Ujian a…");
    }
}
