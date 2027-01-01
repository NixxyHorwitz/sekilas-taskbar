//! Jadwal salat, dihitung di komputer ini dari letak matahari. Sudutnya mengikuti Kementerian
//! Agama: Subuh 20 derajat, Isya 18 derajat, ditambah dua menit pengaman.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose};
use crate::config::Config;
use crate::platform;
use crate::popup::Panel;
use crate::popup::prayer::PrayerPanel;
use crate::store::{civil_from_days, days_from_civil};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::Foundation::SYSTEMTIME;

pub const NAMES: [&str; 6] = ["Subuh", "Terbit", "Zuhur", "Asar", "Magrib", "Isya"];
/// Terbit hanya keterangan, bukan waktu salat.
const SUNRISE: usize = 1;
/// Menit pengaman yang dipakai jadwal resmi.
const SAFETY: f64 = 2.0;
const GREEN: u32 = 0x1F9D72;

const REMIND: u32 = 0;
const CHANGE_CITY: u32 = 1;

const STYLES: &[Style] = &[TEXT_STYLES[0], ("cincin", "Cincin waktu"), TEXT_STYLES[1], TEXT_STYLES[2], TEXT_STYLES[3]];

/// Kota, lintang, dan bujur.
pub const CITIES: [(&str, f64, f64); 40] = [
    ("Ambon", -3.70, 128.18), ("Balikpapan", -1.24, 116.85), ("Banda Aceh", 5.55, 95.32), ("Bandar Lampung", -5.45, 105.27),
    ("Bandung", -6.91, 107.61), ("Banjarmasin", -3.32, 114.59), ("Batam", 1.13, 104.05), ("Bekasi", -6.24, 107.00),
    ("Bengkulu", -3.79, 102.26), ("Bogor", -6.60, 106.80), ("Cirebon", -6.73, 108.55), ("Denpasar", -8.65, 115.22),
    ("Depok", -6.40, 106.82), ("Gorontalo", 0.54, 123.06), ("Jakarta", -6.21, 106.85), ("Jambi", -1.61, 103.61),
    ("Jayapura", -2.53, 140.72), ("Kendari", -3.97, 122.51), ("Kupang", -10.18, 123.61), ("Makassar", -5.15, 119.43),
    ("Malang", -7.98, 112.63), ("Mamuju", -2.68, 118.89), ("Manado", 1.49, 124.84), ("Manokwari", -0.86, 134.06),
    ("Mataram", -8.58, 116.12), ("Medan", 3.59, 98.67), ("Padang", -0.95, 100.35), ("Palangka Raya", -2.21, 113.92),
    ("Palembang", -2.98, 104.75), ("Palu", -0.90, 119.87), ("Pekanbaru", 0.51, 101.45), ("Pontianak", -0.03, 109.34),
    ("Samarinda", -0.50, 117.15), ("Semarang", -6.97, 110.42), ("Serang", -6.12, 106.15), ("Surabaya", -7.25, 112.75),
    ("Surakarta", -7.57, 110.82), ("Tangerang", -6.18, 106.63), ("Ternate", 0.79, 127.38), ("Yogyakarta", -7.80, 110.37),
];

/// Kota yang dipakai: pilihan khusus, atau kota di modul cuaca.
pub fn place(cfg: &Config) -> Option<(String, f64, f64)> {
    let find = |name: &str| {
        let name = name.trim().to_lowercase();
        let city = CITIES.iter().find(|c| !name.is_empty() && (name == c.0.to_lowercase() || name.ends_with(&format!(" {}", c.0.to_lowercase()))));
        city.map(|&(name, latitude, longitude)| (name.to_string(), latitude, longitude))
    };
    find(&cfg.prayer.city).or_else(|| {
        let weather = &cfg.weather;
        let exact = weather.latitude.zip(weather.longitude).filter(|_| !weather.city.trim().is_empty());
        exact.map(|(latitude, longitude)| (weather.city.clone(), latitude, longitude)).or_else(|| find(&weather.city))
    })
}

/// Waktu salat sebuah hari, dalam menit sejak tengah malam. `offset` adalah selisih jam lokal
/// dengan UTC, dalam menit. `None` untuk tempat yang mataharinya tidak terbit atau terbenam.
pub fn times(latitude: f64, longitude: f64, day: i64, offset: i64, adjust: i32) -> Option<[f64; 6]> {
    // Letak matahari menurut almanak USNO, dihitung untuk tengah hari setempat.
    let since = (day - days_from_civil(2000, 1, 1)) as f64 - longitude / 360.0;
    let anomaly = (357.529 + 0.985_600_28 * since).to_radians();
    let mean = (280.459 + 0.985_647_36 * since).rem_euclid(360.0);
    let ecliptic = (mean + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
    let tilt = (23.439 - 0.000_000_36 * since).to_radians();
    let ascension = (tilt.cos() * ecliptic.sin()).atan2(ecliptic.cos()).to_degrees().rem_euclid(360.0);
    let declination = (tilt.sin() * ecliptic.sin()).asin();
    // Selisih jam matahari dengan jam biasa, dalam derajat antara -180 dan 180.
    let equation = (mean - ascension + 180.0).rem_euclid(360.0) - 180.0;
    let noon = 720.0 + offset as f64 - 4.0 * (longitude + equation);

    let latitude = latitude.to_radians();
    // Jarak dari tengah hari sampai matahari berada di ketinggian tertentu.
    let until = |altitude: f64| {
        let cos = (altitude.sin() - latitude.sin() * declination.sin()) / (latitude.cos() * declination.cos());
        (cos.abs() <= 1.0).then(|| cos.acos().to_degrees() * 4.0)
    };
    let below = |degrees: f64| until((-degrees).to_radians());
    // Asar: bayangan sepanjang bendanya, ditambah bayangan saat tengah hari.
    let asr = until((1.0 / (1.0 + (latitude - declination).abs().tan())).atan())?;
    let (fajr, horizon, isha) = (below(20.0)?, below(0.833)?, below(18.0)?);
    let safe = SAFETY + f64::from(adjust);
    // Terbit justru dimajukan, karena menandai habisnya waktu Subuh.
    Some([noon - fajr + safe, noon - horizon - safe, noon + safe, noon + asr + safe, noon + horizon + safe, noon + isha + safe])
}

/// Satu saat di zona waktu tempat salatnya.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub day: i64,
    /// Menit sejak tengah malam.
    pub minute: f64,
    /// Selisih dengan UTC, dalam menit.
    offset: i64,
}

/// `universal` adalah menit UTC sejak 1 Januari 1970, dan `laptop` selisih zona laptop.
fn moment(universal: f64, laptop: i64, longitude: f64) -> Moment {
    // Jam laptop dipakai selama masuk akal untuk tempat itu. Kalau tidak, misalnya laptop sedang
    // di negara lain, dipakai zona menurut letak mataharinya.
    let near = (laptop as f64 - 4.0 * longitude).abs() <= 150.0;
    let offset = if near { laptop } else { (longitude / 15.0).round() as i64 * 60 };
    let local = universal + offset as f64;
    Moment { day: (local / 1440.0).floor() as i64, minute: local.rem_euclid(1440.0), offset }
}

pub fn now(longitude: f64) -> Moment {
    let minutes = |t: SYSTEMTIME| {
        let day = days_from_civil(t.wYear.into(), t.wMonth.into(), t.wDay.into());
        day as f64 * 1440.0 + f64::from(t.wHour) * 60.0 + f64::from(t.wMinute) + f64::from(t.wSecond) / 60.0
    };
    let (local, universal) = unsafe { (minutes(GetLocalTime()), minutes(GetSystemTime())) };
    // Semua zona waktu berkelipatan 15 menit; pembulatan ini juga menutup pergantian menit.
    moment(universal, ((local - universal) / 15.0).round() as i64 * 15, longitude)
}

pub fn clock(minutes: f64) -> String {
    // Dibulatkan ke atas, seperti jadwal cetak.
    let minutes = (minutes.ceil() as i64).rem_euclid(1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub struct Next {
    pub index: usize,
    /// Menit sejak tengah malam hari ini; lebih dari 1440 berarti besok.
    pub at: f64,
    /// Bagian waktu yang sudah lewat sejak salat sebelumnya.
    pub share: f32,
    pub now: Moment,
}

pub fn next(cfg: &Config) -> Option<(String, [f64; 6], Next)> {
    let (city, latitude, longitude) = place(cfg)?;
    let (today, next) = next_after(now(longitude), latitude, longitude, cfg.prayer.adjust)?;
    Some((city, today, next))
}

fn next_after(now: Moment, latitude: f64, longitude: f64, adjust: i32) -> Option<([f64; 6], Next)> {
    let Moment { day, minute, offset } = now;
    let on = |day| times(latitude, longitude, day, offset, adjust);
    let (today, tomorrow, yesterday) = (on(day)?, on(day + 1)?, on(day - 1)?);
    let due = (0..6).filter(|&i| i != SUNRISE).find(|&i| today[i].ceil() > minute);
    let (index, at) = due.map_or((0, tomorrow[0] + 1440.0), |i| (i, today[i]));
    let before = match (due, index) {
        (None, _) => today[5],
        (_, 0) => yesterday[5] - 1440.0,
        (_, 2) => today[0],
        (_, i) => today[i - 1],
    };
    let share = ((minute - before) / (at - before)).clamp(0.0, 1.0) as f32;
    Some((today, Next { index, at, share: (share * 100.0).round() / 100.0, now }))
}

/// "1 j 20 m lagi"
pub fn remaining(next: &Next) -> String {
    let left = (next.at.ceil() - next.now.minute).ceil().max(0.0) as i64;
    if left >= 60 { format!("{} j {} m lagi", left / 60, left % 60) } else { format!("{left} m lagi") }
}

#[derive(Default)]
pub struct Prayer {
    /// Hari dan salat yang sudah diberitahukan.
    told: Option<(i64, usize)>,
}

impl Module for Prayer {
    fn id(&self) -> &'static str {
        "prayer"
    }

    fn name(&self) -> &'static str {
        "Jadwal salat"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let Some((_, _, next)) = next(cfg) else {
            let full = detail == Detail::Full;
            return vec![Element::Info {
                glyph: Some('\u{E708}'),
                top: if detail == Detail::Mini { String::new() } else { "Salat".into() },
                bottom: if full { "Klik, pilih kota".into() } else { String::new() },
                widest: "",
                action: 0,
            }];
        };
        let (name, time, left) = (NAMES[next.index], clock(next.at), remaining(&next));
        let ring = || Element::Mark {
            mark: Mark::Ring { level: next.share, text: String::new(), glyph: Some('\u{E708}'), color: Some(GREEN) },
            action: 0,
        };
        let info = |top: String, bottom: &str| Element::Info { glyph: None, top, bottom: bottom.into(), widest: "", action: 0 };
        match (self.style(cfg), detail) {
            ("cincin", Detail::Full) => vec![ring(), info(format!("{name} {time}"), &left)],
            ("cincin", Detail::Compact) => vec![ring(), info(time, name)],
            ("cincin", Detail::Mini) => vec![ring()],
            (_, Detail::Mini) if self.style(cfg) != "lencana" => vec![info(time, name)],
            (style, _) => {
                let full = format!("{name} {time}");
                let big = format!("{name} · {left}");
                let (value, caption) = match (style, detail) {
                    ("besar", _) => (&time, &big),
                    (_, Detail::Full) => (&full, &left),
                    _ => (&time, &name.to_string()),
                };
                compose(style, detail, Reading { glyph: '\u{E708}', color: Some(GREEN), value, short: &time, widest: "", caption, action: 0 })
            }
        }
    }

    fn rank(&self, cfg: &Config) -> u8 {
        match next(cfg) {
            Some((_, _, next)) if next.at - next.now.minute <= 15.0 => 78,
            Some(_) => 8,
            None => 0,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if !cfg.prayer.remind || !cfg.runs(self.id()) {
            return None;
        }
        let (city, latitude, longitude) = place(cfg)?;
        let Moment { day, minute, offset } = now(longitude);
        let today = times(latitude, longitude, day, offset, cfg.prayer.adjust)?;
        // Hanya di menitnya sendiri, jadi laptop yang baru bangun tidak memberi tahu terlambat.
        let due = (0..6).find(|&i| i != SUNRISE && (0.0..1.0).contains(&(minute - today[i].ceil())))?;
        if self.told.replace((day, due)) == Some((day, due)) {
            return None;
        }
        Some(Notice { title: format!("Waktunya {}", NAMES[due]), body: format!("{} untuk {city}.", clock(today[due])), silent: false })
    }

    fn click(&mut self, _action: u32, cfg: &Config) -> Clicked {
        if place(cfg).is_some() { Clicked::OpenPopup } else { Clicked::OpenSettings }
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(PrayerPanel::default()))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Ingatkan saat waktunya tiba", REMIND, cfg.prayer.remind),
            MenuEntry::action("", '\u{E707}', "Ganti kota", CHANGE_CITY),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            REMIND => cfg.prayer.remind = !cfg.prayer.remind,
            _ => platform::open_settings("prayer"),
        }
    }
}

/// "Jumat, 1 Januari"
pub fn date(day: i64) -> String {
    let (_, month, date) = civil_from_days(day);
    format!("{}, {date} {}", crate::store::weekday(day), crate::store::MONTHS[month as usize - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minutes(text: &str) -> f64 {
        let (h, m) = text.split_once(':').unwrap();
        h.parse::<f64>().unwrap() * 60.0 + m.parse::<f64>().unwrap()
    }

    #[test]
    fn times_are_in_order_everywhere_in_indonesia() {
        for (city, latitude, longitude) in CITIES {
            let offset = if longitude < 114.0 { 420 } else if longitude < 126.0 { 480 } else { 540 };
            for day in (0..366).step_by(9).map(|d| days_from_civil(2027, 1, 1) + d) {
                let t = times(latitude, longitude, day, offset, 0).unwrap();
                assert!(t.is_sorted(), "{city} {t:?}");
                // Di dekat khatulistiwa, siang selalu mendekati 12 jam.
                assert!((680.0..770.0).contains(&(t[4] - t[1])), "{city} {t:?}");
                assert!((660.0..780.0).contains(&t[2]), "{city} {t:?}");
            }
        }
    }

    #[test]
    fn sun_follows_the_almanac() {
        // Titik balik matahari di garis khatulistiwa dan Greenwich, tengah hari UTC.
        let day = days_from_civil(2027, 6, 21);
        let t = times(0.0, 0.0, day, 0, 0).unwrap();
        // Persamaan waktu tanggal ini -1 menit 50 detik.
        assert!((t[2] - SAFETY - 721.8).abs() < 0.5, "{t:?}");
        // Matahari di khatulistiwa: 12 jam ditambah pembiasan sekitar 7,3 menit.
        assert!((t[4] - t[1] - 2.0 * SAFETY - 727.3).abs() < 1.0, "{t:?}");
        // Kutub di musim panas tidak punya malam.
        assert!(times(80.0, 0.0, day, 0, 0).is_none());
        assert_eq!(times(0.0, 0.0, day, 0, 3).unwrap()[2] - t[2], 3.0);
    }

    #[test]
    fn city_comes_from_the_choice_or_the_weather() {
        let mut cfg = Config::default();
        cfg.weather.city = String::new();
        assert!(place(&cfg).is_none());
        cfg.weather.city = "Kota Bandung".into();
        assert_eq!(place(&cfg).unwrap().0, "Bandung");
        (cfg.weather.latitude, cfg.weather.longitude) = (Some(-6.91), Some(107.61));
        assert_eq!(place(&cfg).unwrap(), ("Kota Bandung".into(), -6.91, 107.61));
        cfg.prayer.city = "Medan".into();
        assert_eq!(place(&cfg).unwrap().0, "Medan");
        let (_, today, next) = next(&cfg).unwrap();
        assert!(next.index != SUNRISE && next.at > next.now.minute - 1.0 && today.is_sorted() && (0.0..=1.0).contains(&next.share));
        // Laptop yang jamnya WIB, UTC, atau New York harus menunjukkan jadwal Medan yang sama.
        for hour in 0..24 {
            let at = |laptop| {
                let (today, next) = next_after(moment(29_000_000.0 + 60.0 * hour as f64, laptop, 98.67), 3.59, 98.67, 0).unwrap();
                assert!(today[0] > 240.0 && today[5] < 1260.0 && today.is_sorted() && next.at >= next.now.minute, "{today:?}");
                (next.index, clock(next.at), remaining(&next))
            };
            assert!(at(420) == at(0) && at(0) == at(-300), "jam {hour}");
        }
        assert_eq!([clock(minutes("04:17") + 0.2), clock(1441.0)], ["04:18", "00:01"]);
    }
}
