//! Prakiraan cuaca per jam dan enam hari ke depan.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::modules::weather::{Report, State, degrees, describe};
use crate::render::{Face, Theme};
use crate::sky;
use crate::store::{today, weekday};
use std::sync::{Arc, Mutex};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const CHANGE_CITY: u32 = 1;
const WIDTH: f32 = 320.0;
const PAD: f32 = 16.0;
const HEADER: f32 = 112.0;
const HOURS: f32 = 84.0;
const DAY: f32 = 27.0;
const FOOTER: f32 = 40.0;
/// Prakiraan per jam ditampilkan selang-seling supaya muat.
const COLUMNS: usize = 8;

pub struct WeatherPanel {
    state: Arc<Mutex<State>>,
    fahrenheit: bool,
}

impl WeatherPanel {
    pub fn new(state: Arc<Mutex<State>>, fahrenheit: bool) -> Self {
        Self { state, fahrenheit }
    }

    fn report(&self) -> Result<Report, &'static str> {
        match &*self.state.lock().unwrap() {
            State::Ready(report) => Ok(report.clone()),
            State::Loading => Err("Memuat cuaca…"),
            State::UnknownCity => Err("Kota tidak ditemukan"),
            State::Offline => Err("Tidak ada koneksi internet"),
        }
    }

    fn paint_header(&self, p: &mut Painter, frame: Area, report: &Report) {
        let theme = p.theme;
        let icon = Area::new(frame.x + p.px(PAD), frame.y + p.px(14.0), p.px(60.0), p.px(60.0));
        let (sky, condition) = describe(report.code);
        sky::draw(p.canvas, icon, sky, report.night);
        let left = icon.x + icon.w + p.px(14.0);
        let column = Area::new(left, 0.0, frame.x + frame.w - left - p.px(PAD), p.px(20.0));
        let unit = if self.fahrenheit { "F" } else { "C" };
        let big = format!("{}{unit}", degrees(report.temperature, self.fahrenheit));
        p.text((Face::Strong, 30.0), &big, Area { y: frame.y + p.px(12.0), h: p.px(40.0), ..column }, theme.ink(0xFF), DT_LEFT);
        p.text((Face::Strong, 13.0), &report.city, Area { y: frame.y + p.px(22.0), ..column }, theme.ink(0xFF), DT_RIGHT);
        p.text((Face::Text, 13.0), condition, Area { y: frame.y + p.px(53.0), ..column }, theme.ink(0xC8), DT_LEFT);

        let facts = [
            ("Terasa", degrees(report.feels_like, self.fahrenheit)),
            ("Lembap", format!("{:.0}%", report.humidity)),
            ("Angin", format!("{:.0} km/jam", report.wind)),
        ];
        let width = (frame.w - p.px(2.0 * PAD)) / facts.len() as f32;
        for ((name, value), i) in facts.into_iter().zip(0..) {
            let cell = Area::new(frame.x + p.px(PAD) + width * i as f32, frame.y + p.px(86.0), width, p.px(18.0));
            let offset = theme.measure(Face::Text, 12.0, name) + p.px(5.0);
            p.text((Face::Text, 12.0), name, cell, theme.ink(0x90), DT_LEFT);
            p.text((Face::Strong, 12.0), &value, Area { x: cell.x + offset, w: cell.w - offset, ..cell }, theme.ink(0xE8), DT_LEFT);
        }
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
            sky::draw(p.canvas, icon, describe(hour.code).0, hour.night);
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
            sky::draw(p.canvas, icon, describe(day.code).0, false);
            if day.rain >= 10.0 {
                let area = cell(p, 100.0, 36.0);
                let blue = if theme.is_light() { 0xFF0067C0 } else { 0xFF7CC8FF };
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

impl Panel for WeatherPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height = match self.report() {
            Ok(report) => HEADER + HOURS + 10.0 + DAY * report.days.len() as f32 + FOOTER,
            Err(_) => 130.0,
        };
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let inner = Area::new(frame.x + p.px(PAD), frame.y, frame.w - p.px(2.0 * PAD), frame.h);
        match self.report() {
            Ok(report) => {
                self.paint_header(p, frame, &report);
                let hours = Area { y: frame.y + p.px(HEADER), h: p.px(HOURS - 4.0), ..inner };
                self.paint_hours(p, hours, &report);
                let days = Area { y: frame.y + p.px(HEADER + HOURS + 6.0), ..inner };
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

    fn click(&mut self, _action: u32) -> Response {
        Response::Settings("weather")
    }
}
