//! Gempa terbaru dari data terbuka BMKG. Yang dibaca sama untuk semua orang; jarak ke kota
//! pengguna dihitung di laptop ini. Bukan peringatan dini: datanya datang beberapa menit sesudahnya.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose, glyph, prayer};
use crate::config::Config;
use crate::{http, platform};
use crate::popup::Panel;
use crate::popup::quake::QuakePanel;
use crate::store::{ago, universal};
use crate::web::Pace;
use crate::when::parse_stamp;
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HOST: &str = "www.bmkg.go.id";
/// Yang dirasakan orang, dan yang terakhir di atas magnitudo 5.
const FEEDS: [&str; 2] = ["/publik/gempa/dirasakan", "/publik/gempa"];
const EVERY: Duration = Duration::from_secs(180);
/// Gempa yang lebih lama dari ini, dalam menit, tidak diberitahukan lagi.
const FRESH: i64 = 30;
/// Gempa dekat tetap ditonjolkan selama ini.
const RECENT: i64 = 3 * 60;
/// Dengan "hanya yang dekat", modulnya tampil selama ini.
const SHOWN_FOR: i64 = 24 * 60;

const NOTIFY: u32 = 0;
const NEAR_ONLY: u32 = 1;
const CHANGE_CITY: u32 = 2;

const STYLES: &[Style] = &[("cincin", "Lingkaran magnitudo"), TEXT_STYLES[0], TEXT_STYLES[1], TEXT_STYLES[2], TEXT_STYLES[3]];

#[derive(Clone, Debug, PartialEq)]
pub struct Quake {
    /// Menit UTC sejak 1 Januari 1970.
    pub at: i64,
    pub magnitude: f64,
    pub depth: String,
    pub region: String,
    /// "III Bandung, II-III Bogor"
    pub felt: String,
    /// "Tidak berpotensi tsunami"
    pub warning: String,
    place: (f64, f64),
}

impl Quake {
    fn read(entry: &Value) -> Option<Self> {
        let text = |key: &str| entry[key].as_str().unwrap_or_default().trim().to_string();
        let time = text("DateTime");
        let (latitude, longitude) = entry["Coordinates"].as_str()?.split_once(',')?;
        Some(Self {
            at: parse_stamp(&time.get(..16)?.replace('T', " "))?,
            magnitude: text("Magnitude").parse().ok()?,
            depth: text("Kedalaman"),
            region: capitalized(&text("Wilayah").trim_start_matches("Pusat gempa berada di ")),
            felt: text("Dirasakan"),
            warning: text("Potensi"),
            place: (latitude.trim().parse().ok()?, longitude.trim().parse().ok()?),
        })
    }

    /// "5,4"
    pub fn size(&self) -> String {
        format!("{:.1}", self.magnitude).replace('.', ",")
    }

    pub fn color(&self) -> u32 {
        match self.magnitude {
            m if m < 4.0 => 0x3C8D5A,
            m if m < 5.0 => 0xC98A1B,
            m if m < 6.0 => 0xD9622B,
            _ => 0xC8372D,
        }
    }

    /// Jarak ke sebuah tempat, dalam kilometer.
    pub fn distance(&self, (latitude, longitude): (f64, f64)) -> f64 {
        let (a, b) = (self.place.0.to_radians(), latitude.to_radians());
        let (high, wide) = ((b - a) / 2.0, (longitude - self.place.1).to_radians() / 2.0);
        let half = high.sin().powi(2) + a.cos() * b.cos() * wide.sin().powi(2);
        12_742.0 * half.sqrt().min(1.0).asin()
    }

    /// Getarannya dilaporkan terasa di kota ini, atau pusatnya dekat.
    pub fn near(&self, home: &Home, radius: u32) -> bool {
        let city = home.city.to_lowercase();
        // Cuaca menyebut "Kota Bandung", sedangkan BMKG cukup "Bandung".
        let city = ["kota ", "kabupaten ", "kab. "].iter().fold(city.as_str(), |city, prefix| city.trim_start_matches(prefix));
        self.distance(home.at) <= f64::from(radius) || self.felt.to_lowercase().contains(city)
    }
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Kota pengguna, dari jadwal salat atau cuaca.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    pub city: String,
    at: (f64, f64),
}

impl Home {
    pub fn place(&self) -> (f64, f64) {
        self.at
    }
}

pub fn home(cfg: &Config) -> Option<Home> {
    prayer::place(cfg).map(|(city, latitude, longitude)| Home { city, at: (latitude, longitude) })
}

fn parse(json: &Value) -> Vec<Quake> {
    match &json["Infogempa"]["gempa"] {
        Value::Array(all) => all.iter().filter_map(Quake::read).collect(),
        one => Quake::read(one).into_iter().collect(),
    }
}

/// Menggabungkan kedua sumber, dari yang terbaru. Gempa yang sama bisa ada di keduanya.
fn merge(quakes: Vec<Quake>) -> Vec<Quake> {
    let mut merged: Vec<Quake> = Vec::new();
    for quake in quakes {
        match merged.iter_mut().find(|q| (q.at - quake.at).abs() <= 1 && q.place == quake.place) {
            Some(known) if known.warning.is_empty() => known.warning = quake.warning,
            Some(_) => {}
            None => merged.push(quake),
        }
    }
    merged.sort_by_key(|q| -q.at);
    merged
}

fn fetch() -> Result<Vec<Quake>, ()> {
    let mut all = Vec::new();
    for feed in FEEDS {
        let body = http::get(HOST, feed).map_err(drop)?;
        all.extend(parse(&serde_json::from_slice(&body).map_err(drop)?));
    }
    Ok(merge(all))
}

#[derive(Default)]
pub struct Quakes {
    /// `None` selama belum pernah berhasil dibaca.
    latest: Arc<Mutex<Option<Vec<Quake>>>>,
    pace: Pace,
    /// Gempa terakhir yang diberitahukan.
    told: i64,
}

fn show(quake: &Quake, home: Option<&Home>, style: &str, detail: Detail, now: i64) -> Vec<Element> {
    let size = quake.size();
    let (title, age) = (format!("Gempa M{size}"), ago(now - quake.at));
    let distance = home.map(|h| format!("{:.0} km", quake.distance(h.at)));
    let caption = match &distance {
        Some(distance) => format!("{distance} · {age}"),
        None => age.clone(),
    };
    let ring = || Element::Mark { mark: Mark::Ring { level: 1.0, text: size.clone(), glyph: None, color: Some(quake.color()) }, action: 0 };
    let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: 0 };
    match (style, detail) {
        ("cincin", Detail::Full) => vec![ring(), info(distance.as_deref().unwrap_or("Gempa"), &age)],
        ("cincin", Detail::Compact) => vec![ring(), info(distance.as_deref().unwrap_or("Gempa"), "")],
        ("cincin", Detail::Mini) => vec![ring()],
        _ => {
            let short = format!("M{size}");
            let value = if detail == Detail::Full && style != "besar" { &title } else { &short };
            let caption = if detail == Detail::Full { &caption } else { distance.as_ref().unwrap_or(&age) };
            compose(style, detail, Reading { glyph: glyph("quake"), color: Some(quake.color()), value, short: &short, widest: "", caption, action: 0 })
        }
    }
}

fn notice(quake: &Quake, home: &Home) -> Notice {
    let Quake { region, depth, felt, warning, .. } = quake;
    let mut body = format!("{region}, kedalaman {depth}.");
    for (label, text) in [("Terasa", felt), ("", warning)] {
        if !text.is_empty() {
            body += &format!(" {label}{}{text}.", if label.is_empty() { "" } else { " " });
        }
    }
    // Windows memotong isi yang lebih dari 255 huruf, jadi daftar kotanya yang dipendekkan.
    let mut body: String = body.chars().take(220).collect();
    body += "\nData: BMKG";
    Notice { title: format!("Gempa M{}, {:.0} km dari {}", quake.size(), quake.distance(home.at), home.city), body, silent: false }
}

impl Quakes {
    /// Gempa yang ditampilkan di taskbar.
    fn current(&self, cfg: &Config, now: i64) -> Option<Quake> {
        let latest = self.latest.lock().unwrap();
        let (quakes, home) = (latest.as_ref()?, home(cfg));
        let near = |q: &&Quake| home.as_ref().is_some_and(|h| q.near(h, cfg.quake.radius)) && now - q.at < SHOWN_FOR;
        let close = quakes.iter().find(near);
        if cfg.quake.near_only { close.cloned() } else { close.filter(|q| now - q.at < RECENT).or(quakes.first()).cloned() }
    }
}

impl Module for Quakes {
    fn id(&self) -> &'static str {
        "quake"
    }

    fn name(&self) -> &'static str {
        "Info gempa"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let now = universal();
        match self.current(cfg, now) {
            Some(quake) => show(&quake, home(cfg).as_ref(), self.style(cfg), detail, now),
            None => Vec::new(),
        }
    }

    fn example(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let now = universal();
        let quake = Quake {
            at: now - 12,
            magnitude: 5.4,
            depth: "10 km".into(),
            region: "Laut 60 km barat daya Jakarta".into(),
            felt: String::new(),
            warning: String::new(),
            place: (-7.4, 106.4),
        };
        let home = Home { city: "Jakarta".into(), at: (-6.21, 106.85) };
        show(&quake, Some(&home), self.style(cfg), detail, now)
    }

    fn resting(&self, cfg: &Config) -> bool {
        let now = universal();
        let near = |q: &Quake| home(cfg).is_some_and(|h| q.near(&h, cfg.quake.radius)) && now - q.at < RECENT;
        !self.current(cfg, now).is_some_and(|q| near(&q))
    }

    fn rank(&self, cfg: &Config) -> u8 {
        if self.resting(cfg) { 0 } else { 95 }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        // Pratinjau di jendela pengaturan cukup memakai contoh.
        if platform::is_settings() || !cfg.runs(self.id()) {
            return None;
        }
        let shared = self.latest.clone();
        self.pace.run(EVERY, move || {
            let quakes = fetch();
            let worked = quakes.is_ok();
            if let Ok(quakes) = quakes {
                *shared.lock().unwrap() = Some(quakes);
            }
            worked
        });
        let (now, home) = (universal(), home(cfg).filter(|_| cfg.quake.notify)?);
        let latest = self.latest.lock().unwrap();
        let new = |q: &&Quake| now - q.at < FRESH && q.at > self.told && q.near(&home, cfg.quake.radius);
        let quake = latest.as_ref()?.iter().find(new)?;
        self.told = quake.at;
        Some(notice(quake, &home))
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(QuakePanel::new(self.latest.clone(), home(cfg), cfg.quake.radius)))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Ingatkan kalau ada gempa dekat", NOTIFY, cfg.quake.notify),
            MenuEntry::new("", "Tampil hanya kalau dekat", NEAR_ONLY, cfg.quake.near_only),
            MenuEntry::action("", '\u{E707}', "Kota dan jarak", CHANGE_CITY),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            NOTIFY => cfg.quake.notify = !cfg.quake.notify,
            NEAR_ONLY => cfg.quake.near_only = !cfg.quake.near_only,
            _ => platform::open_settings("quake"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time: &str, place: &str, felt: &str, warning: &str) -> Value {
        serde_json::json!({"DateTime": format!("{time}+00:00"), "Coordinates": place, "Magnitude": "5.4", "Kedalaman": "10 km",
            "Wilayah": "Pusat gempa berada di laut 47 km Tenggara Trenggalek", "Dirasakan": felt, "Potensi": warning})
    }

    #[test]
    fn both_feeds_become_one_list() {
        let felt = serde_json::json!({"Infogempa": {"gempa": [
            entry("2026-12-31T02:16:57", "-9.69,111.77", "IV Blitar, III Kota Denpasar", ""),
            entry("2026-12-31T01:00:00", "-7.93,110.50", "II Bantul", ""), {"Magnitude": "rusak"}]}});
        let last = serde_json::json!({"Infogempa": {"gempa": entry("2026-12-31T02:16:57", "-9.69,111.77", "", "Tidak berpotensi tsunami")}});
        let all = merge([parse(&last), parse(&felt)].concat());
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].size().as_str(), all[0].region.as_str()), ("5,4", "Laut 47 km Tenggara Trenggalek"));
        assert!(parse(&serde_json::json!({})).is_empty());
        let all = merge([parse(&felt), parse(&last)].concat());
        assert_eq!((all[0].felt.contains("Blitar"), all[0].warning.as_str()), (true, "Tidak berpotensi tsunami"));

        let home = |city: &str, at| Home { city: city.into(), at };
        let (malang, denpasar, medan) = (home("Malang", (-7.98, 112.63)), home("Kota Denpasar", (-8.65, 115.22)), home("Medan", (3.59, 98.67)));
        assert!((all[0].distance(malang.at) - 212.0).abs() < 5.0, "{}", all[0].distance(malang.at));
        assert!(all[0].near(&malang, 300) && !all[0].near(&malang, 100));
        // Jauh, tapi dilaporkan terasa.
        assert!(all[0].near(&denpasar, 100) && !all[0].near(&medan, 300));
        let text = notice(&all[0], &malang);
        assert!(text.title.starts_with("Gempa M5,4, 21") && text.body.ends_with("Data: BMKG") && text.body.len() < 255, "{}", text.body);
    }

    #[test]
    fn near_quakes_are_announced_once() {
        let mut cfg = Config::default();
        (cfg.modules, cfg.prayer.city) = (vec!["quake".into()], "Malang".into());
        let now = universal();
        let quake = |age: i64, place| Quake {
            at: now - age, magnitude: 4.5, depth: "5 km".into(), region: "laut".into(), felt: String::new(), warning: String::new(), place,
        };
        let mut quakes = Quakes::default();
        // Giliran bertanya dianggap sedang berjalan, jadi pengujian ini tidak membuka internet.
        quakes.pace.hold();
        let mut told = |list: Vec<Quake>| {
            *quakes.latest.lock().unwrap() = Some(list);
            quakes.tick(&cfg).is_some()
        };
        let (near, far) = ((-9.0, 112.6), (-1.9, 138.2));
        assert!(!told(vec![quake(2, far), quake(45, near)]));
        assert!(told(vec![quake(5, near)]) && !told(vec![quake(5, near)]));
        assert!(told(vec![quake(1, near), quake(5, near)]));
    }

    /// Butuh internet: `cargo test fetches_live_quakes -- --ignored`.
    #[test]
    #[ignore]
    fn fetches_live_quakes() {
        let quakes = fetch().unwrap();
        assert!(quakes.len() >= 10 && quakes.iter().all(|q| q.magnitude > 1.0 && !q.region.is_empty()), "{quakes:?}");
    }
}
