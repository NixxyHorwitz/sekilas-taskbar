//! Cuaca dari Open-Meteo (gratis, tanpa akun). Yang dikirim hanya nama kota pilihan pengguna
//! dan koordinat kota itu; lokasi perangkat tidak pernah dibaca.

use super::{Cell, Clicked, Detail, Element, MenuEntry, Module, Notice, Sky, Style};
use crate::config::{Config, WeatherConfig};
use crate::popup::Panel;
use crate::popup::weather::WeatherPanel;
use crate::store::parse_date;
use crate::{http, platform};
use serde_json::Value;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(15 * 60);
/// Jeda mencoba lagi setelah gagal. Gangguan jaringan biasanya cuma sebentar.
const RETRY: [u64; 4] = [5, 15, 30, 60];

const CITIES: [&str; 14] = [
    "Jakarta", "Bandung", "Bekasi", "Bogor", "Semarang", "Yogyakarta", "Surabaya", "Malang", "Denpasar",
    "Medan", "Palembang", "Pekanbaru", "Balikpapan", "Makassar",
];
const EDIT: u32 = 1000;
const CHOSEN: u32 = 1001;

/// Semua suhu dalam Celsius; diubah ke Fahrenheit hanya saat ditampilkan.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub city: String,
    pub temperature: f64,
    pub feels_like: f64,
    pub humidity: f64,
    /// Kecepatan angin dalam km/jam.
    pub wind: f64,
    pub code: u64,
    pub night: bool,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    /// "15:00"
    pub time: String,
    pub code: u64,
    pub night: bool,
    pub temperature: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub date: i64,
    pub code: u64,
    pub high: f64,
    pub low: f64,
    /// Peluang hujan, dalam persen.
    pub rain: f64,
}

/// Kota yang dicari pengguna, atau kota dari hasil pencarian yang koordinatnya sudah pasti.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// Provinsi dan negara, untuk membedakan nama kembar.
    pub region: String,
    pub at: Option<(f64, f64)>,
}

impl Place {
    fn wanted(cfg: &WeatherConfig) -> Option<Self> {
        let name = cfg.city.trim().to_string();
        let at = cfg.latitude.zip(cfg.longitude);
        (!name.is_empty()).then_some(Self { name, region: String::new(), at })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Loading,
    Ready(Report),
    UnknownCity,
    Offline,
}

#[derive(Default)]
pub struct Weather {
    state: Arc<Mutex<State>>,
    /// Kosong sampai ada kota yang perlu dibaca.
    worker: Option<Sender<Option<Place>>>,
    /// Kota yang terakhir diminta ke worker.
    requested: Option<Place>,
}

fn run(shared: &Mutex<State>, inbox: &Receiver<Option<Place>>) {
    let mut place: Option<Place> = None;
    let mut failures = 0;
    loop {
        let mut wait = REFRESH;
        if let Some(place) = &mut place {
            let answer = fetch(place);
            failures = if answer.is_err() { failures + 1 } else { 0 };
            let state = match answer {
                Ok(Some(report)) => State::Ready(report),
                Ok(None) => State::UnknownCity,
                Err(()) => {
                    wait = Duration::from_secs(RETRY[(failures - 1).min(RETRY.len() - 1)]);
                    // Data lama masih lebih berguna daripada pesan gangguan sesaat.
                    match shared.lock().unwrap().clone() {
                        old @ State::Ready(_) => old,
                        _ => State::Offline,
                    }
                }
            };
            *shared.lock().unwrap() = state;
            platform::wake();
        }
        match inbox.recv_timeout(wait) {
            Ok(next) => {
                // Hanya permintaan terakhir yang penting.
                place = inbox.try_iter().last().unwrap_or(next);
                *shared.lock().unwrap() = State::Loading;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// `Ok(None)` berarti kotanya tidak dikenal.
fn fetch(place: &mut Place) -> Result<Option<Report>, ()> {
    if place.at.is_none() {
        match search(&place.name, 1)?.into_iter().next() {
            Some(found) => *place = found,
            None => return Ok(None),
        }
    }
    let Some((latitude, longitude)) = place.at else { return Ok(None) };
    let path = format!(
        "/v1/forecast?latitude={latitude:.2}&longitude={longitude:.2}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m\
         &hourly=temperature_2m,weather_code,is_day&forecast_hours=16\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &timezone=auto&forecast_days=6"
    );
    parse_report(&get("api.open-meteo.com", &path)?, &place.name).map(Some).ok_or(())
}

fn get(host: &str, path: &str) -> Result<Value, ()> {
    serde_json::from_slice(&http::get(host, path).map_err(drop)?).map_err(drop)
}

/// Mencari kota berdasarkan nama. Memblokir, jadi harus dipanggil di luar thread UI.
pub fn search(name: &str, count: u32) -> Result<Vec<Place>, ()> {
    let path = format!("/v1/search?name={}&count={count}&language=id&format=json", http::encode(name));
    Ok(parse_places(&get("geocoding-api.open-meteo.com", &path)?))
}

fn parse_places(json: &Value) -> Vec<Place> {
    let read = |entry: &Value| {
        let text = |key: &str| entry[key].as_str().unwrap_or_default().to_string();
        let region = [text("admin1"), text("country")].into_iter().filter(|s| !s.is_empty());
        Some(Place {
            name: entry["name"].as_str()?.into(),
            region: region.collect::<Vec<_>>().join(", "),
            at: Some((entry["latitude"].as_f64()?, entry["longitude"].as_f64()?)),
        })
    };
    json["results"].as_array().map_or(Vec::new(), |list| list.iter().filter_map(read).collect())
}

fn parse_report(json: &Value, city: &str) -> Option<Report> {
    let (now, hourly, daily) = (&json["current"], &json["hourly"], &json["daily"]);
    let hours = (0..).map_while(|i| {
        let time = hourly["time"].get(i)?.as_str()?;
        Some(Hour {
            time: time.split('T').nth(1)?.into(),
            code: hourly["weather_code"][i].as_u64()?,
            night: hourly["is_day"][i].as_u64()? == 0,
            temperature: hourly["temperature_2m"][i].as_f64()?,
        })
    });
    let days = (0..).map_while(|i| {
        Some(Day {
            date: parse_date(daily["time"].get(i)?.as_str()?)?,
            code: daily["weather_code"][i].as_u64()?,
            high: daily["temperature_2m_max"][i].as_f64()?,
            low: daily["temperature_2m_min"][i].as_f64()?,
            rain: daily["precipitation_probability_max"][i].as_f64().unwrap_or(0.0),
        })
    });
    Some(Report {
        city: city.into(),
        temperature: now["temperature_2m"].as_f64()?,
        feels_like: now["apparent_temperature"].as_f64()?,
        humidity: now["relative_humidity_2m"].as_f64()?,
        wind: now["wind_speed_10m"].as_f64()?,
        code: now["weather_code"].as_u64()?,
        night: now["is_day"].as_u64()? == 0,
        hours: hours.collect(),
        days: days.collect(),
    })
}

/// Kode cuaca WMO ke ikon dan keterangan.
pub fn describe(code: u64) -> (Sky, &'static str) {
    match code {
        0 | 1 => (Sky::Clear, "Cerah"),
        2 => (Sky::PartlyCloudy, "Cerah berawan"),
        3 => (Sky::Cloudy, "Berawan"),
        45 | 48 => (Sky::Fog, "Berkabut"),
        51..=57 => (Sky::Drizzle, "Gerimis"),
        65 | 67 | 82 => (Sky::Rain, "Hujan lebat"),
        61..=66 | 80 | 81 => (Sky::Rain, "Hujan"),
        71..=77 | 85 | 86 => (Sky::Snow, "Salju"),
        95..=99 => (Sky::Storm, "Badai petir"),
        _ => (Sky::Unknown, "Tidak diketahui"),
    }
}

pub fn degrees(celsius: f64, fahrenheit: bool) -> String {
    let value = if fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    // Tanpa ini, -0,4 tertulis "-0°".
    format!("{:.0}°", value.round() + 0.0)
}

const STYLES: &[Style] =
    &[("ikon", "Ikon"), ("kartu", "Kartu langit"), ("besar", "Suhu besar"), ("rinci", "Rinci"), ("teks", "Teks saja")];

/// Warna langit untuk latar kartu. Setengah tembus supaya tulisannya terbaca di kedua tema.
fn tint(sky: Sky, night: bool) -> (u32, u32) {
    match sky {
        _ if night => (0x803A_4A86, 0x8022_2B57),
        Sky::Clear | Sky::PartlyCloudy => (0x7046_9CF0, 0x7085_C3FA),
        Sky::Rain | Sky::Drizzle => (0x704B_6C93, 0x7068_8FB8),
        Sky::Storm => (0x804E_4A78, 0x806E_6A9C),
        _ => (0x707C_8CA6, 0x7097_A6BE),
    }
}

impl Module for Weather {
    fn id(&self) -> &'static str {
        "weather"
    }

    fn name(&self) -> &'static str {
        "Cuaca"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let message = |top: &str, bottom: &str| (Sky::Unknown, false, top.to_string(), bottom.to_string());
        let style = self.style(cfg);
        let mut report = None;
        let (sky, night, mut top, mut bottom) = if cfg.weather.city.is_empty() {
            message("Cuaca", "Klik, pilih kota")
        } else {
            match &*self.state.lock().unwrap() {
                State::Loading => message("Cuaca", "Memuat…"),
                State::UnknownCity => message("Cuaca", "Kota tidak ditemukan"),
                State::Offline => message("Cuaca", "Tidak ada koneksi"),
                State::Ready(r) => {
                    let (sky, condition) = describe(r.code);
                    let unit = if cfg.weather.fahrenheit { "F" } else { "C" };
                    let temperature = degrees(r.temperature, cfg.weather.fahrenheit);
                    report = Some(r.clone());
                    if detail == Detail::Full {
                        (sky, r.night, format!("{temperature}{unit}  {}", r.city), condition.to_string())
                    } else {
                        (sky, r.night, temperature, String::new())
                    }
                }
            }
        };
        if detail != Detail::Full {
            bottom.clear();
        }
        if detail == Detail::Mini {
            top.clear();
        }
        let Some(report) = report.filter(|_| style != "ikon") else {
            return vec![Element::Weather { sky, night, top, bottom, action: 0 }];
        };
        let icon = || Element::Weather { sky, night, top: String::new(), bottom: String::new(), action: 0 };
        let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: 0 };
        let temperature = degrees(report.temperature, cfg.weather.fahrenheit);
        let condition = describe(report.code).1;
        match (style, detail) {
            ("kartu", _) => vec![Element::Back { tint: Some(tint(sky, night)) }, Element::Weather { sky, night, top, bottom, action: 0 }],
            ("besar", Detail::Full) => vec![icon(), Element::Big { text: temperature, widest: "", action: 0 }, info(&report.city, condition)],
            ("besar", Detail::Compact) => vec![icon(), Element::Big { text: temperature, widest: "", action: 0 }],
            ("besar", Detail::Mini) => vec![Element::Big { text: temperature, widest: "", action: 0 }],
            ("teks", Detail::Full) => vec![info(&format!("{temperature} {}", report.city), condition)],
            ("teks", Detail::Compact) => vec![info(&temperature, condition)],
            ("teks", Detail::Mini) => vec![info(&temperature, "")],
            ("rinci", Detail::Full) => {
                let cell = |label: &str, value: String| Cell { label: label.into(), value, widest: "", heat: 0.0 };
                let today = report.days.first();
                let mut cells = vec![
                    cell("Terasa", degrees(report.feels_like, cfg.weather.fahrenheit)),
                    cell("Lembap", format!("{:.0}%", report.humidity)),
                ];
                if let Some(day) = today {
                    cells.push(cell("Hujan", format!("{:.0}%", day.rain)));
                    cells.push(cell("Maks", degrees(day.high, cfg.weather.fahrenheit)));
                }
                vec![Element::Weather { sky, night, top: temperature, bottom: condition.into(), action: 0 }, Element::Table { cells, action: 0 }]
            }
            ("rinci", Detail::Compact) => vec![Element::Weather { sky, night, top: temperature, bottom: condition.into(), action: 0 }],
            _ => vec![icon()],
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        let wanted = Place::wanted(&cfg.weather).filter(|_| cfg.shows(self.id()));
        if wanted != self.requested {
            let state = &self.state;
            let worker = self.worker.get_or_insert_with(|| {
                let (sender, inbox) = channel();
                let shared = state.clone();
                std::thread::spawn(move || run(&shared, &inbox));
                sender
            });
            let _ = worker.send(wanted.clone());
            self.requested = wanted;
        }
        None
    }

    fn click(&mut self, _action: u32, cfg: &Config) -> Clicked {
        if cfg.weather.city.is_empty() {
            return Clicked::OpenSettings;
        }
        Clicked::OpenPopup
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(WeatherPanel::new(self.state.clone(), cfg.weather.fahrenheit)))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let mut items: Vec<MenuEntry> = CITIES
            .iter()
            .zip(0..)
            .map(|(city, id)| MenuEntry::new("Kota", *city, id, cfg.weather.city.eq_ignore_ascii_case(city)))
            .collect();
        // Kota hasil pencarian tidak ada di daftar, tapi tetap harus terlihat sebagai yang dipilih.
        if !cfg.weather.city.is_empty() && !items.iter().any(|e| e.checked) {
            items.insert(0, MenuEntry::new("Kota", &cfg.weather.city, CHOSEN, true));
        }
        items.push(MenuEntry::action("Kota", '\u{E721}', "Cari kota lain", EDIT));
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        if id == EDIT {
            platform::open_settings("weather");
        } else if let Some(city) = CITIES.get(id as usize) {
            cfg.weather = WeatherConfig { city: city.to_string(), fahrenheit: cfg.weather.fahrenheit, ..Default::default() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_open_meteo_answers() {
        let found = parse_places(&serde_json::json!({"results": [
            {"name": "Bandung", "latitude": -6.9, "longitude": 107.6, "admin1": "Jawa Barat", "country": "Indonesia"},
            {"name": "Tanpa koordinat"}
        ]}));
        assert_eq!(found, [Place { name: "Bandung".into(), region: "Jawa Barat, Indonesia".into(), at: Some((-6.9, 107.6)) }]);
        assert!(parse_places(&serde_json::json!({"generationtime_ms": 0.1})).is_empty());

        let forecast = serde_json::json!({
            "current": {"temperature_2m": 30.3, "apparent_temperature": 36.6, "relative_humidity_2m": 73,
                        "is_day": 1, "weather_code": 51, "wind_speed_10m": 9.4},
            "hourly": {"time": ["2026-12-31T15:00", "2026-12-31T16:00"], "temperature_2m": [30.3, 29.0],
                       "weather_code": [51, 95], "is_day": [1, 0]},
            "daily": {"time": ["2026-12-31"], "weather_code": [95], "temperature_2m_max": [31.5],
                      "temperature_2m_min": [25.3], "precipitation_probability_max": [null]}
        });
        let report = parse_report(&forecast, "Jakarta").unwrap();
        assert_eq!((report.temperature, report.days[0].high, report.night), (30.3, 31.5, false));
        assert_eq!((report.hours[1].time.as_str(), report.hours[1].night), ("16:00", true));
        assert_eq!((report.days.len(), report.days[0].rain), (1, 0.0));
        assert_eq!(describe(report.code), (Sky::Drizzle, "Gerimis"));
        assert_eq!(parse_report(&serde_json::json!({"error": true}), "Jakarta"), None);
    }

    #[test]
    fn degrees_convert_and_never_show_minus_zero() {
        assert_eq!([degrees(30.3, false), degrees(30.0, true), degrees(-0.4, false)], ["30°", "86°", "0°"]);
    }

    #[test]
    fn city_names_are_escaped() {
        assert_eq!(http::encode("Kota Baru&x=1"), "Kota%20Baru%26x%3D1");
    }

    /// Butuh internet: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn fetches_live_weather() {
        let mut place = Place { name: "Jakarta".into(), region: String::new(), at: None };
        let report = fetch(&mut place).unwrap().unwrap();
        assert!((10.0..50.0).contains(&report.temperature), "{report:?}");
        assert_eq!((report.hours.len(), report.days.len()), (16, 6));
        assert!(place.at.is_some());
        assert_eq!(fetch(&mut Place { name: "zzqqxxyy".into(), region: String::new(), at: None }), Ok(None));
    }
}
