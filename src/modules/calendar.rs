//! Tanggal hari ini, dengan kalender sebulan di pop-upnya.

use super::{Clicked, Detail, Element, Mark, Module, Reading, Style, compose};
use crate::config::Config;
use crate::popup::Panel;
use crate::popup::calendar::CalendarPanel;
use crate::store::{MONTHS, civil_from_days, today, weekday};

const RED: u32 = 0xE5484D;

const STYLES: &[Style] =
    &[("sobek", "Kalender sobek"), ("ikon", "Ikon"), ("lencana", "Lencana"), ("kartu", "Kartu"), ("besar", "Angka besar")];

/// "Jan", "Agu", dan seterusnya.
pub fn short_month(month: i64) -> &'static str {
    &MONTHS[month as usize - 1][..3]
}

pub struct Calendar;

impl Module for Calendar {
    fn id(&self) -> &'static str {
        "calendar"
    }

    fn name(&self) -> &'static str {
        "Kalender"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let today = today();
        let (year, month, day) = civil_from_days(today);
        let (name, month_name) = (weekday(today), MONTHS[month as usize - 1]);
        let page = Element::Mark {
            mark: Mark::Page { head: short_month(month).to_uppercase(), number: day.to_string(), color: RED },
            action: 0,
        };
        let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: 0 };
        match (self.style(cfg), detail) {
            ("sobek", Detail::Full) => vec![page, info(name, &format!("{month_name} {year}"))],
            ("sobek", Detail::Compact) => vec![page, info(&name[..3], short_month(month))],
            ("sobek", Detail::Mini) => vec![page],
            (style, _) => {
                let (value, caption) = match (style, detail) {
                    ("besar", _) => (day.to_string(), format!("{name} · {month_name}")),
                    (_, Detail::Full) => (format!("{day} {month_name}"), name.to_string()),
                    _ => (format!("{day} {}", short_month(month)), name.to_string()),
                };
                compose(style, detail, Reading {
                    glyph: '\u{E787}',
                    color: Some(RED),
                    value: &value,
                    short: &if style == "besar" { day.to_string() } else { format!("{day}/{month}") },
                    widest: "",
                    caption: &caption,
                    action: 0,
                })
            }
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(CalendarPanel::new(today())))
    }
}
