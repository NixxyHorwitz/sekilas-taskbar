//! Cuaca dari Open-Meteo (gratis, tanpa akun). Yang dikirim hanya nama kota pilihan pengguna
//! dan koordinat kota itu; lokasi perangkat tidak pernah dibaca.

use super::{Cell, Clicked, Detail, Element, MenuEntry, Module, Notice, Sky, Style};
use crate::config::{Config, WeatherConfig};
use crate::popup::Panel;
use crate::popup::weather::WeatherPanel;
use crate::store::{parse_date, universal};
use crate::web::Pace;
use crate::{http, platform};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(15 * 60);

const CITIES: [&str; 14] = [
    "Jakarta", "Bandung", "Bekasi", "Bogor", "Semarang", "Yogyakarta", "Surabaya", "Malang", "Denpasar",
    "Medan", "Palembang", "Pekanbaru", "Balikpapan", "Makassar",
];
const EDIT: u32 = 1000;
const CHOSEN: u32 = 1001;
const RAIN_ALERT: u32 = 1002;
const ANIMATE: u32 = 1003;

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
    pub rain: Rain,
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
    /// Kota yang sedang diikuti.
    asked: Arc<Mutex<Option<Place>>>,
    found: Arc<Mutex<Option<Place>>>,
    pace: Pace,
    /// Hujan yang sedang mendekat atau turun ini sudah diberitahukan.
    warned: bool,
}

impl Weather {
    /// Memberi tahu sekali per hujan, sebelum turun.
    fn warn(&mut self, outlook: Outlook, raining: bool, city: &str) -> Option<Notice> {
        let near = matches!(outlook, Outlook::Starts(minutes) if minutes <= SOON);
        let over = matches!(outlook, Outlook::Dry) || matches!(outlook, Outlook::Starts(minutes) if minutes > SOON + 30);
        let first = !self.warned;
        self.warned = if over { false } else { self.warned || near || !matches!(outlook, Outlook::Starts(_)) };
        (first && near && !raining).then(|| Notice {
            title: format!("{} di {city}", outlook.short().unwrap_or_default()),
            body: "Perkiraan dari Open-Meteo, bisa meleset sedikit.".into(),
            silent: false,
        })
    }
}

/// Satu kali bertanya. `found` menyimpan koordinat kotanya untuk pertanyaan berikutnya.
fn ask(shared: &Mutex<State>, asked: &Mutex<Option<Place>>, found: &Mutex<Option<Place>>, wanted: &Place) -> bool {
    let mut place = found.lock().unwrap().clone().unwrap_or_else(|| wanted.clone());
    let answer = fetch(&mut place);
    // Selama menunggu, kotanya mungkin sudah diganti.
    if asked.lock().unwrap().as_ref() != Some(wanted) {
        return true;
    }
    *found.lock().unwrap() = Some(place);
    let worked = answer.is_ok();
    let mut state = shared.lock().unwrap();
    *state = match (answer, std::mem::take(&mut *state)) {
        (Ok(Some(report)), _) => State::Ready(report),
        (Ok(None), _) => State::UnknownCity,
        // Data lama masih lebih berguna daripada pesan gangguan sesaat.
        (Err(()), old @ State::Ready(_)) => old,
        (Err(()), _) => State::Offline,
    };
    worked
}

/// Hujan dalam beberapa jam ke depan, per seperempat jam.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rain {
    /// Awal seperempat jam pertama, dalam menit UTC sejak 1 Januari 1970.
    pub start: i64,
    /// Milimeter dalam tiap seperempat jam.
    pub amounts: Vec<f64>,
}

/// Di bawah ini, tanahnya belum tentu basah.
const WET: f64 = 0.15;
const SLOT: i64 = 15;
/// Hujan diberitahukan kalau mulainya kurang dari ini, dalam menit.
const SOON: i64 = 45;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outlook {
    Dry,
    /// Mulai sekian menit lagi.
    Starts(i64),
    /// Berhenti sekian menit lagi.
    Stops(i64),
    /// Hujan sampai akhir perkiraan.
    Lasting,
}

impl Rain {
    pub fn outlook(&self, now: i64) -> Outlook {
        let wet = |slot: usize| self.amounts[slot] >= WET;
        let Ok(first) = usize::try_from((now - self.start).div_euclid(SLOT)) else { return Outlook::Dry };
        if first >= self.amounts.len() {
            return Outlook::Dry;
        }
        let until = |slot: usize| {
            let minutes = self.start + slot as i64 * SLOT - now;
            // Perkiraannya per seperempat jam, jadi menitnya cukup kelipatan lima.
            ((minutes + 2) / 5 * 5).max(5)
        };
        let change = (first..self.amounts.len()).find(|&k| wet(k) != wet(first));
        match (wet(first), change) {
            (false, None) => Outlook::Dry,
            (false, Some(k)) => Outlook::Starts(until(k)),
            (true, Some(k)) => Outlook::Stops(until(k)),
            (true, None) => Outlook::Lasting,
        }
    }

    /// Bagian yang belum lewat, paling banyak tiga jam.
    pub fn ahead(&self, now: i64) -> &[f64] {
        let first = ((now - self.start).div_euclid(SLOT).max(0) as usize).min(self.amounts.len());
        &self.amounts[first..self.amounts.len().min(first + 12)]
    }
}

impl Outlook {
    /// Kalimat pendek untuk taskbar. Hujan yang masih lama belum perlu disebut.
    pub fn short(self) -> Option<String> {
        match self {
            Self::Starts(minutes) if minutes <= 60 => Some(format!("Hujan ±{minutes} mnt lagi")),
            Self::Stops(minutes) if minutes <= 60 => Some(format!("Reda ±{minutes} mnt lagi")),
            _ => None,
        }
    }

    pub fn long(self) -> String {
        let time = |minutes: i64| match (minutes / 60, minutes % 60) {
            (0, m) => format!("{m} menit"),
            (h, 0) => format!("{h} jam"),
            (h, m) => format!("{h} jam {m} menit"),
        };
        match self {
            Self::Dry => "Tidak ada hujan dalam waktu dekat".into(),
            Self::Starts(minutes) => format!("Hujan mulai sekitar {} lagi", time(minutes)),
            Self::Stops(minutes) => format!("Hujan reda sekitar {} lagi", time(minutes)),
            Self::Lasting => "Hujan masih lama".into(),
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
         &minutely_15=precipitation&forecast_minutely_15=14&timezone=auto&forecast_days=6"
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

/// Mencari sampai tingkat kecamatan. Yang tidak dikenal Open-Meteo dicari di OpenStreetMap:
/// banyak kecamatan di sana hanya tercatat lewat kantornya, yang memang ada di tengah wilayahnya.
pub fn look_up(text: &str) -> Result<Vec<Place>, ()> {
    if let Some(at) = coordinates(text) {
        let region = format!("{}, {}", at.0, at.1);
        return Ok(vec![Place { name: "Lokasi pilihan".into(), region, at: Some(at) }]);
    }
    let bare = text.trim();
    let bare = bare.get(..10).filter(|head| head.eq_ignore_ascii_case("kecamatan ")).map_or(bare, |head| &bare[head.len()..]);
    let path = format!("/search?q={}&format=jsonv2&limit=10&accept-language=id&countrycodes=id", http::encode(&format!("Kecamatan {bare}")));
    let (cities, districts) = (search(bare, 5), get("nominatim.openstreetmap.org", &path).map(|json| parse_districts(&json)));
    let whole = cities.is_ok() && districts.is_ok();
    let mut places = [districts.unwrap_or_default(), cities.unwrap_or_default()].concat();
    if places.is_empty() && !whole {
        return Err(());
    }
    let same = |a: &Place, b: &Place| {
        let near = a.at.zip(b.at).is_some_and(|(a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.08);
        near && a.name.eq_ignore_ascii_case(&b.name)
    };
    let mut k = 0;
    while k < places.len() {
        if places[..k].iter().any(|p| same(p, &places[k])) { drop(places.remove(k)) } else { k += 1 }
    }
    Ok(places)
}

/// "-6.885, 107.615", seperti yang disalin dari Google Maps.
fn coordinates(text: &str) -> Option<(f64, f64)> {
    let (latitude, longitude) = text.split_once(',')?;
    let at: (f64, f64) = (latitude.trim().parse().ok()?, longitude.trim().parse().ok()?);
    (at.0.abs() <= 90.0 && at.1.abs() <= 180.0).then_some(at)
}

fn parse_districts(json: &Value) -> Vec<Place> {
    let read = |entry: &Value| {
        let full = entry["name"].as_str()?;
        let office = ["Kantor Kecamatan ", "Kantor Camat "].iter().find_map(|head| full.strip_prefix(head));
        // Toko atau restoran yang kebetulan bernama sama tidak ikut.
        let area = matches!(entry["category"].as_str()?, "place" | "boundary");
        let name = office.or(area.then_some(full))?;
        let number = |key: &str| entry[key].as_str()?.parse::<f64>().ok();
        // "Kantor Kecamatan X, Jalan Y, Desa, Kabupaten, Provinsi, 40135, Indonesia"
        let parts: Vec<&str> = entry["display_name"].as_str()?.split(", ").skip(1).filter(|p| p.parse::<u32>().is_err()).collect();
        let parts = &parts[..parts.len().saturating_sub(1)];
        let region = parts[parts.len().saturating_sub(2)..].join(", ");
        Some(Place { name: name.into(), region, at: Some((number("lat")?, number("lon")?)) })
    };
    json.as_array().map_or(Vec::new(), |list| list.iter().filter_map(read).collect())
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
    let quarters = &json["minutely_15"];
    let first = quarters["time"][0].as_str().and_then(|t| crate::when::parse_stamp(&t.replace('T', " ")));
    let offset = json["utc_offset_seconds"].as_i64().unwrap_or(0) / 60;
    let amounts = quarters["precipitation"].as_array().map(|all| all.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect());
    // Tiap angka adalah jumlah seperempat jam sebelum waktu yang tertulis.
    let rain = first.zip(amounts).map(|(first, amounts)| Rain { start: first - offset - SLOT, amounts }).unwrap_or_default();
    Some(Report {
        rain,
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
        let moves = cfg.weather.animate && platform::animations() && !platform::still();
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
                    let condition = r.rain.outlook(universal()).short().unwrap_or(condition.into());
                    let unit = if cfg.weather.fahrenheit { "F" } else { "C" };
                    let temperature = degrees(r.temperature, cfg.weather.fahrenheit);
                    report = Some(r.clone());
                    if detail == Detail::Full {
                        (sky, r.night, format!("{temperature}{unit}  {}", r.city), condition)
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
            return vec![Element::Weather { sky, night, moves, top, bottom, action: 0 }];
        };
        let icon = || Element::Weather { sky, night, moves, top: String::new(), bottom: String::new(), action: 0 };
        let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: 0 };
        let temperature = degrees(report.temperature, cfg.weather.fahrenheit);
        let condition = &report.rain.outlook(universal()).short().unwrap_or(describe(report.code).1.into());
        match (style, detail) {
            ("kartu", _) => vec![Element::Back { tint: Some(tint(sky, night)) }, Element::Weather { sky, night, moves, top, bottom, action: 0 }],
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
                vec![Element::Weather { sky, night, moves, top: temperature, bottom: condition.clone(), action: 0 }, Element::Table { cells, action: 0 }]
            }
            ("rinci", Detail::Compact) => vec![Element::Weather { sky, night, moves, top: temperature, bottom: condition.clone(), action: 0 }],
            _ => vec![icon()],
        }
    }

    fn rank(&self, _cfg: &Config) -> u8 {
        let State::Ready(report) = &*self.state.lock().unwrap() else { return 0 };
        match report.rain.outlook(universal()) {
            Outlook::Starts(minutes) if minutes <= SOON => 80,
            _ => 10,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        let wanted = Place::wanted(&cfg.weather).filter(|_| cfg.runs(self.id()));
        if *self.asked.lock().unwrap() != wanted {
            self.asked.lock().unwrap().clone_from(&wanted);
            *self.state.lock().unwrap() = State::Loading;
            (self.found, self.pace, self.warned) = (Arc::default(), Pace::default(), false);
        }
        let wanted = wanted?;
        let (state, asked, found) = (self.state.clone(), self.asked.clone(), self.found.clone());
        self.pace.run(REFRESH, move || ask(&state, &asked, &found, &wanted));
        let (outlook, raining, city) = match &*self.state.lock().unwrap() {
            State::Ready(r) if cfg.weather.rain_alert => {
                let raining = matches!(describe(r.code).0, Sky::Rain | Sky::Storm);
                (r.rain.outlook(universal()), raining, r.city.clone())
            }
            _ => return None,
        };
        self.warn(outlook, raining, &city)
    }

    fn click(&mut self, _action: u32, cfg: &Config) -> Clicked {
        if cfg.weather.city.is_empty() {
            return Clicked::OpenSettings;
        }
        Clicked::OpenPopup
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(WeatherPanel::new(self.state.clone(), &cfg.weather)))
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
        items.push(MenuEntry::new("", "Ingatkan sebelum hujan", RAIN_ALERT, cfg.weather.rain_alert));
        items.push(MenuEntry::new("", "Ikon bergerak", ANIMATE, cfg.weather.animate));
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        if id == EDIT {
            platform::open_settings("weather");
        } else if id == RAIN_ALERT {
            cfg.weather.rain_alert = !cfg.weather.rain_alert;
        } else if id == ANIMATE {
            cfg.weather.animate = !cfg.weather.animate;
        } else if let Some(city) = CITIES.get(id as usize) {
            cfg.weather = WeatherConfig { city: city.to_string(), latitude: None, longitude: None, ..cfg.weather.clone() };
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

        let districts = parse_districts(&serde_json::json!([
            {"category": "office", "name": "Kantor Kecamatan Coblong", "lat": "-6.885", "lon": "107.615",
             "display_name": "Kantor Kecamatan Coblong, Jalan Sangkuriang, Dago, Bandung, Jawa Barat, 40135, Indonesia"},
            {"category": "amenity", "name": "Warung Kecamatan", "lat": "-6.1", "lon": "107.0", "display_name": "Warung Kecamatan, Indonesia"},
            {"category": "boundary", "name": "Ubud", "lat": "-8.5", "lon": "115.2", "display_name": "Ubud, Bali, Indonesia"}
        ]));
        let place = |name: &str, region: &str, at| Place { name: name.into(), region: region.into(), at: Some(at) };
        assert_eq!(districts, [place("Coblong", "Bandung, Jawa Barat", (-6.885, 107.615)), place("Ubud", "Bali", (-8.5, 115.2))]);
        assert_eq!(coordinates(" -6.885, 107.615 "), Some((-6.885, 107.615)));
        assert_eq!((coordinates("Bandung, Jawa Barat"), coordinates("-96, 10"), coordinates("6")), (None, None, None));

        let forecast = serde_json::json!({
            "current": {"temperature_2m": 30.3, "apparent_temperature": 36.6, "relative_humidity_2m": 73,
                        "is_day": 1, "weather_code": 51, "wind_speed_10m": 9.4},
            "hourly": {"time": ["2026-12-31T15:00", "2026-12-31T16:00"], "temperature_2m": [30.3, 29.0],
                       "weather_code": [51, 95], "is_day": [1, 0]},
            "daily": {"time": ["2026-12-31"], "weather_code": [95], "temperature_2m_max": [31.5],
                      "temperature_2m_min": [25.3], "precipitation_probability_max": [null]},
            "utc_offset_seconds": 25200,
            "minutely_15": {"time": ["2026-12-31T15:00", "2026-12-31T15:15"], "precipitation": [0.0, 1.5]}
        });
        let report = parse_report(&forecast, "Jakarta").unwrap();
        assert_eq!((report.temperature, report.days[0].high, report.night), (30.3, 31.5, false));
        assert_eq!((report.hours[1].time.as_str(), report.hours[1].night), ("16:00", true));
        assert_eq!((report.days.len(), report.days[0].rain), (1, 0.0));
        assert_eq!(describe(report.code), (Sky::Drizzle, "Gerimis"));
        // 14:45 WIB adalah 07:45 UTC.
        assert_eq!(report.rain, Rain { start: crate::when::parse_stamp("2026-12-31 07:45").unwrap(), amounts: vec![0.0, 1.5] });
        assert_eq!(parse_report(&serde_json::json!({"error": true}), "Jakarta"), None);
    }

    #[test]
    fn rain_is_announced_once_before_it_falls() {
        let rain = |amounts: &[f64]| Rain { start: 0, amounts: amounts.to_vec() };
        let shower = rain(&[0.0, 0.05, 0.0, 0.8, 2.0, 0.1, 0.0]);
        assert_eq!([0, 24, 46, 74].map(|t| shower.outlook(t)), [Outlook::Starts(45), Outlook::Starts(20), Outlook::Stops(30), Outlook::Stops(5)]);
        assert_eq!([76, 999, -99].map(|t| shower.outlook(t)), [Outlook::Dry; 3]);
        assert_eq!(rain(&[1.0, 1.0]).outlook(3), Outlook::Lasting);
        assert_eq!((shower.ahead(50), shower.ahead(999).len()), (&shower.amounts[3..], 0));
        assert_eq!(Outlook::Starts(75).long(), "Hujan mulai sekitar 1 jam 15 menit lagi");

        let mut weather = Weather::default();
        let mut told = |outlook, raining| weather.warn(outlook, raining, "Jakarta").map(|n| n.title);
        assert_eq!(told(Outlook::Starts(60), false), None);
        assert_eq!(told(Outlook::Starts(45), false).as_deref(), Some("Hujan ±45 mnt lagi di Jakarta"));
        // Hujan yang sama, termasuk saat perkiraannya mundur sedikit.
        for same in [Outlook::Starts(20), Outlook::Starts(60), Outlook::Starts(30), Outlook::Stops(40), Outlook::Starts(30)] {
            assert_eq!(told(same, false), None, "{same:?}");
        }
        told(Outlook::Dry, false);
        assert!(told(Outlook::Starts(30), false).is_some());
        // Di luar sudah hujan, jadi tidak ada yang perlu diingatkan.
        told(Outlook::Dry, false);
        assert_eq!(told(Outlook::Starts(15), true), None);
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
    fn finds_live_districts() {
        let found = look_up("kecamatan coblong").unwrap();
        let (latitude, longitude) = found[0].at.unwrap();
        assert!((latitude + 6.9).abs() < 0.1 && (longitude - 107.6).abs() < 0.1, "{found:?}");
        assert!(look_up("Tokyo").unwrap().iter().any(|p| p.region.contains("Jepang")));
        assert!(look_up("zzqqxxyy").unwrap().is_empty());
    }

    /// Butuh internet: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn fetches_live_weather() {
        let mut place = Place { name: "Jakarta".into(), region: String::new(), at: None };
        let report = fetch(&mut place).unwrap().unwrap();
        assert!((10.0..50.0).contains(&report.temperature), "{report:?}");
        assert_eq!((report.hours.len(), report.days.len(), report.rain.amounts.len()), (16, 6, 14));
        let now = universal();
        assert!((0..30).contains(&(now - report.rain.start)), "{:?} {now}", report.rain);
        assert!(place.at.is_some());
        assert_eq!(fetch(&mut Place { name: "zzqqxxyy".into(), region: String::new(), at: None }), Ok(None));
    }
}
