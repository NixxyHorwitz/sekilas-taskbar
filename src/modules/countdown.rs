//! Hitung mundur ke tanggal penting.

use super::calendar::short_month;
use super::{Clicked, Detail, Element, Mark, Module, Reading, Style, compose};
use crate::config::Config;
use crate::store::{civil_from_days, parse_date, today};

pub struct Countdown;

const GLYPH: char = '\u{E7C1}';
const VIOLET: u32 = 0x7C5CFC;
const STYLES: &[Style] = &[
    ("ikon", "Ikon"),
    ("kalender", "Lembar kalender"),
    ("cincin", "Cincin"),
    ("lencana", "Lencana"),
    ("kartu", "Kartu"),
    ("besar", "Angka besar"),
];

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
        let style = self.style(cfg);
        let Some(day) = parse_date(&cfg.countdown.date) else {
            return match detail {
                Detail::Mini => vec![Element::Icon { glyph: GLYPH, action: 0 }],
                _ => compose("ikon", detail, Reading {
                    glyph: GLYPH,
                    color: None,
                    value: "Hitung mundur",
                    short: "",
                    widest: "",
                    caption: if detail == Detail::Full { "Klik, pilih tanggal" } else { "" },
                    action: 0,
                }),
            };
        };
        let days = day - today();
        let left = short(days);
        let name = match (title.is_empty(), detail) {
            (true, Detail::Full) => "Hitung mundur".into(),
            (true, _) => "Tersisa".into(),
            (_, Detail::Full) => shorten(title, 20),
            _ => shorten(title, 10),
        };
        let info = |top: String, bottom: String| Element::Info { glyph: None, top, bottom, widest: "", action: 0 };
        match (style, detail) {
            ("kalender", _) => {
                let (_, month, date) = civil_from_days(day);
                let mark = Mark::Page { head: short_month(month).to_uppercase(), number: date.to_string(), color: VIOLET };
                let page = Element::Mark { mark, action: 0 };
                match detail {
                    Detail::Full => vec![page, info(name, describe(days))],
                    Detail::Compact => vec![page, info(left, String::new())],
                    Detail::Mini => vec![page],
                }
            }
            ("cincin", _) => {
                // Cincin mengisi selama seratus hari terakhir.
                let level = (1.0 - days as f32 / 100.0).clamp(0.0, 1.0);
                let ring = Element::Mark { mark: Mark::Ring { level, text: days.abs().min(999).to_string(), glyph: None, color: Some(VIOLET) }, action: 0 };
                match detail {
                    Detail::Full => vec![ring, info(name, describe(days))],
                    Detail::Compact => vec![ring, info(name, String::new())],
                    Detail::Mini => vec![ring],
                }
            }
            ("besar", Detail::Full) => {
                let unit = if days >= 0 { "hari lagi" } else { "hari lalu" };
                compose(style, detail, Reading {
                    glyph: GLYPH,
                    color: None,
                    value: &days.abs().to_string(),
                    short: "",
                    widest: "",
                    caption: &format!("{unit} · {name}"),
                    action: 0,
                })
            }
            (_, Detail::Mini) if style != "lencana" => vec![info(left, String::new())],
            _ => {
                // Judul dulu, karena angkanya baru berarti setelah tahu ini hitungan apa.
                let below = if detail == Detail::Full { describe(days) } else { left };
                let (value, caption) = if style == "besar" { (below, String::new()) } else { (name, below) };
                compose(style, detail, Reading { glyph: GLYPH, color: Some(VIOLET), value: &value, short: "", widest: "", caption: &caption, action: 0 })
            }
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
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
