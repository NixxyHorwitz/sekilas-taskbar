//! Jam kota lain. Waktu musim panas mengikuti data zona waktu milik Windows.

use super::{Clicked, Detail, Element, Mark, Module, Notice, Reading, Style, compose};
use crate::config::Config;
use crate::platform::fixed_text;
use crate::store::days_from_civil;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::*;

/// Nama kota dan zona waktunya di Windows.
pub const CITIES: [(&str, &str); 24] = [
    ("Jakarta", "SE Asia Standard Time"),
    ("Makassar", "Singapore Standard Time"),
    ("Jayapura", "Tokyo Standard Time"),
    ("Singapura", "Singapore Standard Time"),
    ("Bangkok", "SE Asia Standard Time"),
    ("Tokyo", "Tokyo Standard Time"),
    ("Seoul", "Korea Standard Time"),
    ("Beijing", "China Standard Time"),
    ("Sydney", "AUS Eastern Standard Time"),
    ("Auckland", "New Zealand Standard Time"),
    ("New Delhi", "India Standard Time"),
    ("Dubai", "Arabian Standard Time"),
    ("Mekkah", "Arab Standard Time"),
    ("Istanbul", "Turkey Standard Time"),
    ("Moskwa", "Russian Standard Time"),
    ("Kairo", "Egypt Standard Time"),
    ("Berlin", "W. Europe Standard Time"),
    ("Paris", "Romance Standard Time"),
    ("London", "GMT Standard Time"),
    ("UTC", "UTC"),
    ("São Paulo", "E. South America Standard Time"),
    ("New York", "Eastern Standard Time"),
    ("Chicago", "Central Standard Time"),
    ("Los Angeles", "Pacific Standard Time"),
];

const STYLES: &[Style] = &[
    ("ikon", "Ikon"),
    ("jarum", "Jam jarum"),
    ("lipat", "Jam lipat"),
    ("lencana", "Lencana"),
    ("kartu", "Kartu"),
    ("besar", "Angka besar"),
];

#[derive(Default)]
pub struct Clock {
    city: String,
    zone: Option<DYNAMIC_TIME_ZONE_INFORMATION>,
}

fn find_zone(city: &str) -> Option<DYNAMIC_TIME_ZONE_INFORMATION> {
    let key = CITIES.iter().find(|(name, _)| *name == city)?.1;
    for index in 0.. {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        if unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } != 0 {
            break;
        }
        if fixed_text(&zone.TimeZoneKeyName) == key {
            return Some(zone);
        }
    }
    None
}

/// Jam di zona itu, dan selisih tanggalnya dengan jam lokal.
fn time_in(zone: &DYNAMIC_TIME_ZONE_INFORMATION) -> Option<(u16, u16, i64)> {
    let mut there = SYSTEMTIME::default();
    let here = unsafe {
        SystemTimeToTzSpecificLocalTimeEx(Some(zone), &GetSystemTime(), &mut there).ok()?;
        GetLocalTime()
    };
    let day = |t: SYSTEMTIME| days_from_civil(t.wYear.into(), t.wMonth.into(), t.wDay.into());
    Some((there.wHour, there.wMinute, day(there) - day(here)))
}

fn format_time(hour: u16, minute: u16, hour12: bool) -> String {
    if hour12 {
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

impl Module for Clock {
    fn id(&self) -> &'static str {
        "clock"
    }

    fn name(&self) -> &'static str {
        "Jam dunia"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let now = self.zone.as_ref().and_then(time_in);
        let (top, days) = match now {
            Some((hour, minute, days)) => (format_time(hour, minute, cfg.clock.hour12), days),
            None => ("--:--".into(), 0),
        };
        let bottom = match days {
            _ if detail == Detail::Mini => cfg.clock.city.chars().take(3).collect::<String>().to_uppercase(),
            _ if detail == Detail::Compact => cfg.clock.city.clone(),
            0 => cfg.clock.city.clone(),
            days if days > 0 => format!("{} · besok", cfg.clock.city),
            _ => format!("{} · kemarin", cfg.clock.city),
        };
        let info = |top: String, bottom: String| Element::Info { glyph: None, top, bottom, widest: "", action: 0 };
        let (hour, minute, _) = now.unwrap_or_default();
        let dial = Element::Mark { mark: Mark::Dial { hour, minute }, action: 0 };
        let shown = if cfg.clock.hour12 { (hour + 11) % 12 + 1 } else { hour };
        match (self.style(cfg), detail) {
            ("jarum", Detail::Full) => vec![dial, info(top, bottom)],
            ("jarum", Detail::Compact) => vec![dial, info(top, String::new())],
            ("jarum", Detail::Mini) => vec![dial],
            ("lipat", Detail::Full | Detail::Compact) => {
                let cards = Element::Mark { mark: Mark::Flip(vec![format!("{shown:02}"), format!("{minute:02}")]), action: 0 };
                if detail == Detail::Compact {
                    return vec![cards];
                }
                let half = if cfg.clock.hour12 { if hour < 12 { "AM" } else { "PM" } } else { "" };
                let note = match days {
                    0 => half.to_string(),
                    days => [half, if days > 0 { "besok" } else { "kemarin" }].join(" ").trim().to_string(),
                };
                vec![cards, info(cfg.clock.city.clone(), note)]
            }
            // Mini: jam 12-an tanpa AM dan PM supaya tetap sempit.
            (_, Detail::Mini) => vec![info(top.split(' ').next().unwrap_or_default().into(), bottom)],
            (style, _) => compose(style, detail, Reading {
                glyph: '\u{E774}',
                color: None,
                value: &top,
                short: &top,
                widest: "00:00",
                caption: &bottom,
                action: 0,
            }),
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if self.city != cfg.clock.city && cfg.shows(self.id()) {
            self.city.clone_from(&cfg.clock.city);
            self.zone = find_zone(&self.city);
        }
        None
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenSettings
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftovers_after_the_name_are_ignored() {
        let name: Vec<u16> = "Tokyo Standard Time\0\u{7f}\0sisa".encode_utf16().collect();
        assert_eq!(fixed_text(&name), "Tokyo Standard Time");
    }

    #[test]
    fn every_city_has_a_working_zone() {
        for (city, _) in CITIES {
            assert!(find_zone(city).as_ref().and_then(time_in).is_some(), "{city}");
        }
        assert!(find_zone("Atlantis").is_none());
    }

    #[test]
    fn tokyo_is_two_hours_ahead_of_jakarta() {
        let minutes = |city| {
            let (h, m, day) = time_in(&find_zone(city).unwrap()).unwrap();
            day * 1440 + i64::from(h) * 60 + i64::from(m)
        };
        assert!((119..=121).contains(&(minutes("Tokyo") - minutes("Jakarta"))));
    }

    #[test]
    fn twelve_hour_clock_has_no_zero() {
        assert_eq!(format_time(0, 5, true), "12:05 AM");
        assert_eq!(format_time(12, 0, true), "12:00 PM");
        assert_eq!(format_time(23, 59, true), "11:59 PM");
        assert_eq!(format_time(7, 3, false), "07:03");
    }
}
