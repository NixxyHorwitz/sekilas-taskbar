//! Prakiraan cuaca per jam dan enam hari ke depan.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::WeatherConfig;
use crate::modules::Sky;
use crate::modules::weather::{Outlook, Report, State, degrees, describe};
use crate::platform;
use crate::render::{Face, Theme};
use crate::scene::{self, Scene};
use crate::sky;
use crate::store::{today, universal, weekday};
use std::sync::{Arc, Mutex};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const CHANGE_CITY: u32 = 1;
const WIDTH: f32 = 320.0;
const PAD: f32 = 16.0;
/// Jarak kartu langit ke tepi pop-up, dan tingginya.
const EDGE: f32 = 8.0;
const CARD: f32 = 112.0;
const HEADER: f32 = CARD + 2.0 * EDGE + 2.0;
/// Tinggi baris angka di dasar kartu langit.
const FACTS: f32 = 27.0;
/// Jeda antar gambar langitnya, dalam milidetik: yang jatuh cepat, dan yang hanya melayang.
const FALLING: u32 = 33;
const DRIFTING: u32 = 50;
const HOURS: f32 = 84.0;
/// Grafik hujan tiga jam ke depan, hanya kalau memang ada hujannya.
const RAIN: f32 = 66.0;
const DAY: f32 = 27.0;
const FOOTER: f32 = 40.0;
/// Prakiraan per jam ditampilkan selang-seling supaya muat.
const COLUMNS: usize = 8;

pub struct WeatherPanel {
    state: Arc<Mutex<State>>,
    fahrenheit: bool,
    moves: bool,
}

impl WeatherPanel {
    pub fn new(state: Arc<Mutex<State>>, cfg: &WeatherConfig) -> Self {
        Self { state, fahrenheit: cfg.fahrenheit, moves: cfg.animate_popup && platform::animations() && !platform::still() }
    }

    fn card(p: &Painter, frame: Area) -> Area {
        let edge = p.px(EDGE).round();
        Area::new(frame.x + edge, frame.y + edge, frame.w - 2.0 * edge, p.px(CARD).round())
    }

    fn report(&self) -> Result<Report, &'static str> {
        match &*self.state.lock().unwrap() {
            State::Ready(report) => Ok(report.clone()),
            State::Loading => Err("Memuat cuaca…"),
            State::UnknownCity => Err("Kota tidak ditemukan"),
            State::Offline => Err("Tidak ada koneksi internet"),
        }
    }

    /// Kartu langit: pemandangannya, lalu keadaan sekarang di atasnya.
    fn paint_header(&self, p: &mut Painter, a: Area, report: &Report) {
        let theme = p.theme;
        let (sky, condition) = describe(report.code);
        let (time, radius) = (theme.clock, p.px(9.0));
        let icon = Area::new(a.x + p.px(10.0), a.y + p.px(12.0), p.px(60.0), p.px(60.0));
        let scene = Scene { sky, night: report.night, wind: report.wind as f32, time, sun: (40.0, 42.0) };
        scene::paint(p.canvas, a, radius, p.px(1.0), &scene);
        let strip = Area { y: a.y + a.h - p.px(FACTS), h: p.px(FACTS), ..a };
        p.canvas.set_mask(Some((a, radius)));
        p.canvas.fill(strip, 0.0, 0x4A00_0000);
        p.canvas.set_mask(None);
        sky::draw(p.canvas, icon, sky, report.night, self.moves.then_some(time));

        // Langitnya tidak pernah terang benar, jadi tulisannya selalu putih.
        let white = |alpha: u32| alpha << 24 | 0xFF_FFFF;
        let left = icon.x + icon.w + p.px(14.0);
        let column = Area::new(left, 0.0, a.x + a.w - left - p.px(12.0), p.px(20.0));
        let unit = if self.fahrenheit { "F" } else { "C" };
        let big = format!("{}{unit}", degrees(report.temperature, self.fahrenheit));
        let size = theme.measure(Face::Strong, 30.0, &big) + p.px(10.0);
        p.text((Face::Strong, 30.0), &big, Area { y: a.y + p.px(10.0), h: p.px(40.0), ..column }, white(0xFF), DT_LEFT);
        let city = Area { x: left + size, y: a.y + p.px(12.0), w: column.w - size, ..column };
        p.text((Face::Strong, 13.0), &report.city, city, white(0xFF), DT_RIGHT);
        p.text((Face::Text, 13.0), condition, Area { y: a.y + p.px(51.0), ..column }, white(0xF0), DT_LEFT);

        let facts = [
            ("Terasa", degrees(report.feels_like, self.fahrenheit)),
            ("Lembap", format!("{:.0}%", report.humidity)),
            ("Angin", format!("{:.0} km/jam", report.wind)),
        ];
        let gap = p.px(5.0);
        let wide = facts.each_ref().map(|(name, value)| theme.measure(Face::Text, 12.0, name) + gap + theme.measure(Face::Strong, 12.0, value));
        let room = a.w - p.px(24.0);
        // Rata kiri, tengah, dan kanan, supaya angin kencang pun muat.
        let free = ((room - wide.iter().sum::<f32>()) / 2.0).max(0.0);
        let mut x = a.x + p.px(12.0);
        for ((name, value), wide) in facts.into_iter().zip(wide) {
            let offset = wide - theme.measure(Face::Strong, 12.0, &value);
            p.text((Face::Text, 12.0), name, Area { x, w: wide, ..strip }, white(0xC8), DT_LEFT);
            p.text((Face::Strong, 12.0), &value, Area { x: x + offset, w: wide - offset + p.px(3.0), ..strip }, white(0xFF), DT_LEFT);
            x += wide + free;
        }
    }

    fn paint_rain(&self, p: &mut Painter, a: Area, report: &Report) {
        let (theme, now) = (p.theme, universal());
        let blue = if theme.is_light() { 0xFF0A6AC2 } else { 0xFF7CC8FF };
        p.canvas.fill(a, p.px(8.0), blue & 0x1CFF_FFFF);
        let line = Area::new(a.x + p.px(10.0), a.y + p.px(6.0), a.w - p.px(20.0), p.px(16.0));
        p.text((Face::Strong, 12.0), &report.rain.outlook(now).long(), line, theme.ink(0xF0), DT_LEFT);
        let bars = Area::new(line.x + p.px(28.0), a.y + p.px(25.0), line.w - p.px(64.0), p.px(26.0));
        let ahead = report.rain.ahead(now);
        let step = bars.w / ahead.len().max(1) as f32;
        for (amount, k) in ahead.iter().zip(0..) {
            // Akar membuat gerimis tetap terlihat di samping hujan deras.
            let level = (*amount as f32 / 5.0).sqrt().min(1.0);
            let tall = (bars.h * level).max(p.px(2.0));
            let bar = Area::new(bars.x + step * k as f32, bars.y + bars.h - tall, step - p.px(3.0), tall);
            p.canvas.fill(bar, p.px(2.0), if *amount > 0.0 { blue } else { theme.ink(0x28) });
        }
        let ends = Area { y: bars.y + bars.h - p.px(13.0), h: p.px(14.0), ..line };
        p.text((Face::Text, 11.0), "Kini", ends, theme.ink(0x90), DT_LEFT);
        p.text((Face::Text, 11.0), "3 jam", ends, theme.ink(0x90), DT_RIGHT);
    }

    fn paint_hours(&self, p: &mut Painter, a: Area, report: &Report) {
        let theme = p.theme;
        p.canvas.fill(a, p.px(8.0), theme.ink(0x0C));
        let width = a.w / COLUMNS as f32;
        for (hour, i) in report.hours.iter().step_by(2).take(COLUMNS).zip(0..) {
            let cell = Area::new(a.x + width * i as f32, a.y, width, p.px(16.0));
            let time = if i == 0 { "Kini" } else { hour.time.split(':').next().unwrap_or("") };
            p.text((Face::Text, 11.0), time, Area { y: a.y + p.px(8.0), ..cell }, theme.ink(0x90), DT_CENTER);
            let size = p.px(24.0);
            let icon = Area::new(cell.x + (width - size) / 2.0, a.y + p.px(26.0), size, size);
            sky::draw(p.canvas, icon, describe(hour.code).0, hour.night, None);
            let value = degrees(hour.temperature, self.fahrenheit);
            p.text((Face::Strong, 12.0), &value, Area { y: a.y + p.px(53.0), ..cell }, theme.ink(0xF0), DT_CENTER);
        }
    }

    fn paint_days(&self, p: &mut Painter, a: Area, report: &Report) {
        let theme = p.theme;
        let lowest = report.days.iter().map(|d| d.low).fold(f64::MAX, f64::min);
        let highest = report.days.iter().map(|d| d.high).fold(f64::MIN, f64::max);
        let range = (highest - lowest).max(1.0);
        for (day, i) in report.days.iter().zip(0..) {
            let row = Area::new(a.x, a.y + p.px(DAY * i as f32), a.w, p.px(DAY));
            let cell = |p: &Painter, from: f32, width: f32| Area { x: a.x + p.px(from), w: p.px(width), ..row };
            let name = if day.date == today() { "Hari ini" } else { weekday(day.date) };
            let area = cell(p, 0.0, 72.0);
            p.text((Face::Text, 13.0), name, area, theme.ink(0xF0), DT_LEFT);
            let icon = Area::new(a.x + p.px(74.0), row.y + p.px(3.0), p.px(21.0), p.px(21.0));
            sky::draw(p.canvas, icon, describe(day.code).0, false, None);
            if day.rain >= 10.0 {
                let area = cell(p, 100.0, 36.0);
                let blue = if theme.is_light() { 0xFF0A6AC2 } else { 0xFF7CC8FF };
                p.text((Face::Text, 11.0), &format!("{:.0}%", day.rain), area, blue, DT_LEFT);
            }
            let area = cell(p, 136.0, 32.0);
            p.text((Face::Text, 12.0), &degrees(day.low, self.fahrenheit), area, theme.ink(0xA0), DT_RIGHT);
            let track = Area::new(a.x + p.px(178.0), row.y + p.px(11.5), a.w - p.px(178.0 + 42.0), p.px(4.0));
            p.canvas.fill(track, track.h, theme.ink(0x20));
            let at = |value: f64| ((value - lowest) / range) as f32 * track.w;
            let span = Area { x: track.x + at(day.low), w: (at(day.high) - at(day.low)).max(track.h), ..track };
            p.canvas.fill(span, track.h, 0xFFFFB454);
            let area = Area { x: a.x + a.w - p.px(36.0), w: p.px(36.0), ..row };
            p.text((Face::Strong, 12.0), &degrees(day.high, self.fahrenheit), area, theme.ink(0xF0), DT_RIGHT);
        }
    }
}

fn rain_height(report: &Report) -> f32 {
    if report.rain.outlook(universal()) == Outlook::Dry { 0.0 } else { RAIN }
}

impl Panel for WeatherPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height = match self.report() {
            Ok(report) => HEADER + rain_height(&report) + HOURS + 10.0 + DAY * report.days.len() as f32 + FOOTER,
            Err(_) => 130.0,
        };
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let inner = Area::new(frame.x + p.px(PAD), frame.y, frame.w - p.px(2.0 * PAD), frame.h);
        match self.report() {
            Ok(report) => {
                let card = Self::card(p, frame);
                self.paint_header(p, card, &report);
                let top = HEADER + rain_height(&report);
                if top > HEADER {
                    self.paint_rain(p, Area { y: frame.y + p.px(HEADER), h: p.px(RAIN - 8.0), ..inner }, &report);
                }
                let hours = Area { y: frame.y + p.px(top), h: p.px(HOURS - 4.0), ..inner };
                self.paint_hours(p, hours, &report);
                let days = Area { y: frame.y + p.px(top + HOURS + 6.0), ..inner };
                self.paint_days(p, days, &report);
            }
            Err(message) => {
                let area = Area { h: frame.h - p.px(30.0), ..inner };
                p.text((Face::Text, 13.0), message, area, theme.ink(0xC0), DT_CENTER);
            }
        }
        let row = Area { y: frame.y + frame.h - p.px(34.0), h: p.px(26.0), ..inner };
        p.text((Face::Text, 11.0), "Data: Open-Meteo", row, theme.ink(0x80), DT_LEFT);
        let button = Area { x: row.x + row.w - p.px(80.0), w: p.px(80.0), ..row };
        let accent = p.accent();
        p.button("Ganti kota", button, accent, CHANGE_CITY);
    }

    fn pace(&self) -> Option<u32> {
        let State::Ready(report) = &*self.state.lock().unwrap() else { return None };
        let falls = matches!(describe(report.code).0, Sky::Drizzle | Sky::Rain | Sky::Snow | Sky::Storm);
        self.moves.then_some(if falls { FALLING } else { DRIFTING })
    }

    fn live(&mut self, p: &mut Painter, frame: Area) -> Option<Area> {
        let (report, card) = (self.report().ok()?, Self::card(p, frame));
        // Sudut kartunya tembus, jadi latar pop-up di bawahnya dikembalikan dulu.
        let back = p.back();
        p.canvas.fill(card, 0.0, back);
        self.paint_header(p, card, &report);
        Some(card)
    }

    fn click(&mut self, _action: u32) -> Response {
        Response::Settings("weather")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
use crate::modules::weather::{Hour, Rain};

    fn report(code: u64, night: bool, wind: f64) -> Report {
        Report {
            city: "Coblong".into(), temperature: 29.0, feels_like: 33.0, humidity: 80.0, wind, code, night,
            hours: vec![Hour { time: "14:00".into(), code, night, temperature: 28.0 }; 16], days: Vec::new(), rain: Rain::default(),
        }
    }

    /// Semua langit siang dan malam, lalu ikonnya dari waktu ke waktu: `cargo test sky_scenes -- --ignored`.
    #[test]
    #[ignore]
    fn sky_scenes() {
        let codes = [(0, 6.0), (2, 14.0), (3, 30.0), (45, 2.0), (51, 5.0), (63, 9.0), (73, 12.0), (95, 26.0)];
        let mut theme = Theme::new(120, false);
        let (w, h) = (1560, 8 * 150);
        let mut canvas = Canvas::new(w, h).unwrap();
        canvas.fill(Area::new(0.0, 0.0, w as f32, h as f32), 0.0, 0xFF1D1E24);
        let panel = WeatherPanel::new(Arc::default(), &WeatherConfig::default());
        for ((code, wind), row) in codes.into_iter().zip(0..) {
            let y = 5.0 + row as f32 * 150.0;
            for (night, x) in [(false, 5.0), (true, 395.0)] {
                theme.clock = 12.0 * 5.2 + 0.05;
                let mut p = Painter::new(&mut canvas, &theme, None);
                panel.paint_header(&mut p, Area::new(x, y, 380.0, 140.0), &report(code, night, wind));
            }
            for k in 0..8 {
                let (sky, time) = (describe(code).0, 3.4 + k as f32 * 0.13);
                for (night, line) in [(false, 0.0), (true, 70.0)] {
                    sky::draw(&mut canvas, Area::new(790.0 + k as f32 * 92.0, y + 2.0 + line, 64.0, 64.0), sky, night, Some(time));
                }
            }
        }
        let mut out = b"BM".to_vec();
        for value in [54 + w * h * 4, 0, 54, 40, w, -h, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            out.extend(value.to_le_bytes());
        }
        out.extend(canvas.pixels().into_iter().flat_map(u32::to_le_bytes));
        std::fs::write(std::env::temp_dir().join("langit.bmp"), out).unwrap();
    }

    /// Yang digambar ulang sebagian harus sama persis dengan gambar utuhnya.
    #[test]
    fn a_live_frame_equals_a_full_one() {
        for light in [false, true] {
            let mut theme = Theme::new(120, light);
            let state = Arc::new(Mutex::new(State::Ready(report(63, false, 20.0))));
            let mut panel = WeatherPanel::new(state, &WeatherConfig::default());
            let size = panel.size(&theme);
            let frame = Area::new(0.0, 0.0, size.0, size.1);
            let (w, h) = (size.0 as i32, size.1 as i32);
            let full = |panel: &mut WeatherPanel, theme: &Theme| {
                let mut canvas = Canvas::new(w, h).unwrap();
                let back = Painter::new(&mut canvas, theme, None).back();
                canvas.fill(frame, 0.0, back);
                panel.paint(&mut Painter::new(&mut canvas, theme, None), frame);
                canvas
            };
            let mut canvas = full(&mut panel, &theme);
            for clock in [1.0, 2.5, 77.0] {
                theme.clock = clock;
                let changed = panel.live(&mut Painter::new(&mut canvas, &theme, None), frame).unwrap();
                assert!(changed.h < size.1 / 2.0);
                assert!(canvas.pixels() == full(&mut panel, &theme).pixels(), "{light} {clock}");
            }
        }
    }
}
