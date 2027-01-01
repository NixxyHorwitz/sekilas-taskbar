//! Jadwal salat hari ini.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::modules::prayer::{NAMES, clock, date, next, remaining};
use crate::render::{Face, Theme};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 250.0;
const PAD: f32 = 14.0;
const HEADER: f32 = 68.0;
const ROW: f32 = 30.0;
const FOOTER: f32 = 36.0;
const GREEN: u32 = 0xFF1F9D72;
const CHANGE: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    city: String,
    times: [String; 6],
    index: usize,
    tomorrow: bool,
    left: String,
    share: f32,
    day: i64,
}

#[derive(Default)]
pub struct PrayerPanel {
    shown: Option<Shown>,
}

impl Panel for PrayerPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        (theme.px(WIDTH).round(), theme.px(HEADER + 6.0 * ROW + FOOTER).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), frame.y, frame.w - p.px(2.0 * PAD), p.px(20.0));
        let Some(shown) = &self.shown else {
            p.text((Face::Text, 12.5), "Pilih kota dulu di pengaturan", frame, theme.ink(0xA0), DT_CENTER);
            return;
        };
        let name = NAMES[shown.index];
        let title = Area { y: frame.y + p.px(12.0), ..column };
        p.text((Face::Strong, 15.0), &format!("{name} {}", shown.left), title, theme.ink(0xFF), DT_LEFT);
        let bar = Area { y: frame.y + p.px(38.0), h: p.px(4.0), ..column };
        p.canvas.fill(bar, bar.h, theme.ink(0x20));
        p.canvas.fill(Area { w: (bar.w * shown.share).max(bar.h), ..bar }, bar.h, GREEN);
        let below = Area { y: frame.y + p.px(45.0), h: p.px(17.0), ..column };
        p.text((Face::Text, 11.5), &date(shown.day), below, theme.ink(0xA0), DT_LEFT);
        for (time, k) in shown.times.iter().zip(0..) {
            let row = Area::new(frame.x + p.px(PAD - 6.0), frame.y + p.px(HEADER + ROW * k as f32), column.w + p.px(12.0), p.px(ROW - 2.0));
            let on = k == shown.index && !shown.tomorrow;
            if on {
                p.canvas.fill(row, p.px(7.0), GREEN);
            }
            // Terbit bukan waktu salat, jadi ditulis lebih redup.
            let ink = if on { p.canvas.on(GREEN) } else { theme.ink(if k == 1 { 0x78 } else { 0xE8 }) };
            let inside = Area { x: row.x + p.px(10.0), w: row.w - p.px(20.0), ..row };
            p.text((Face::Text, 13.0), NAMES[k], inside, ink, DT_LEFT);
            p.text((Face::Strong, 13.0), time, inside, ink, DT_RIGHT);
        }
        let row = Area { y: frame.y + frame.h - p.px(FOOTER - 6.0), h: p.px(24.0), ..column };
        p.text((Face::Text, 11.5), &shown.city, Area { w: row.w - p.px(74.0), ..row }, theme.ink(0x90), DT_LEFT);
        let button = Area { x: row.x + row.w - p.px(70.0), w: p.px(70.0), ..row };
        let accent = p.accent();
        p.button("Ganti kota", button, accent, CHANGE);
    }

    fn click(&mut self, _action: u32) -> Response {
        Response::Settings("prayer")
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        let shown = next(cfg).map(|(city, times, next)| Shown {
            city,
            times: times.map(clock),
            index: next.index,
            tomorrow: next.at > 1440.0,
            left: remaining(&next),
            share: next.share,
            day: next.now.day,
        });
        std::mem::replace(&mut self.shown, shown.clone()) != shown
    }
}
