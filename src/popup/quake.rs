//! Daftar gempa terakhir di Indonesia.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::modules::quake::{Home, Quake};
use crate::platform;
use crate::render::{Face, Theme};
use crate::store::{ago, universal};
use std::sync::{Arc, Mutex};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT};

const WIDTH: f32 = 330.0;
const PAD: f32 = 12.0;
const HEADER: f32 = 36.0;
const ROW: f32 = 48.0;
const FOOTER: f32 = 34.0;
const MOST: usize = 6;
const OPEN: u32 = 1;

pub struct QuakePanel {
    latest: Arc<Mutex<Option<Vec<Quake>>>>,
    home: Option<Home>,
    radius: u32,
    /// Yang tampil, dan menit saat digambar.
    shown: (Option<Vec<Quake>>, i64),
}

impl QuakePanel {
    pub fn new(latest: Arc<Mutex<Option<Vec<Quake>>>>, home: Option<Home>, radius: u32) -> Self {
        let shown = (latest.lock().unwrap().clone(), universal());
        Self { latest, home, radius, shown }
    }

    fn rows(&self) -> &[Quake] {
        self.shown.0.as_deref().map_or(&[], |all| &all[..all.len().min(MOST)])
    }
}

impl Panel for QuakePanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let rows = self.rows().len().max(1) as f32;
        (theme.px(WIDTH).round(), theme.px(HEADER + rows * ROW + FOOTER).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), frame.y + p.px(9.0), frame.w - p.px(2.0 * PAD), p.px(20.0));
        p.text((Face::Strong, 14.0), "Gempa terakhir", column, theme.ink(0xFF), DT_LEFT);
        if self.rows().is_empty() {
            let text = if self.shown.0.is_some() { "Belum ada data gempa" } else { "Memuat data BMKG…" };
            p.text((Face::Text, 12.5), text, Area { y: frame.y + p.px(HEADER), h: p.px(ROW), ..column }, theme.ink(0xA0), DT_CENTER);
        }
        for (quake, k) in self.rows().iter().zip(0..) {
            let row = Area::new(frame.x + p.px(6.0), frame.y + p.px(HEADER + ROW * k as f32), frame.w - p.px(12.0), p.px(ROW - 3.0));
            if self.home.as_ref().is_some_and(|h| quake.near(h, self.radius)) {
                p.canvas.fill(row, p.px(8.0), 0x2400_0000 | quake.color());
            }
            let side = p.px(34.0);
            let disc = Area::new(row.x + p.px(6.0), row.y + (row.h - side) / 2.0, side, side);
            p.canvas.fill(disc, side / 2.0, 0xFF00_0000 | quake.color());
            p.text((Face::Strong, 13.0), &quake.size(), disc, p.canvas.on(0xFF00_0000 | quake.color()), DT_CENTER);
            let left = disc.x + side + p.px(10.0);
            let text = Area::new(left, row.y + p.px(5.0), row.x + row.w - left - p.px(8.0), p.px(18.0));
            p.text((Face::Strong, 12.5), &quake.region, text, theme.ink(0xF4), DT_LEFT);
            let mut facts = vec![ago(self.shown.1 - quake.at), format!("sedalam {}", quake.depth)];
            if let Some(home) = &self.home {
                facts.insert(1, format!("{:.0} km dari {}", quake.distance(home.place()), home.city));
            }
            let below = Area { y: text.y + text.h, h: p.px(16.0), ..text };
            p.text((Face::Text, 11.5), &facts.join(" · "), below, theme.ink(0xA8), DT_LEFT);
        }
        let row = Area { y: frame.y + frame.h - p.px(FOOTER - 4.0), h: p.px(24.0), ..column };
        p.text((Face::Text, 11.0), "Data: BMKG. Bukan peringatan dini.", row, theme.ink(0x88), DT_LEFT);
        let button = Area { x: row.x + row.w - p.px(84.0), w: p.px(84.0), ..row };
        let accent = p.accent();
        p.button("Buka BMKG", button, accent, OPEN);
    }

    fn click(&mut self, _action: u32) -> Response {
        platform::open("https://www.bmkg.go.id/gempabumi", "");
        Response::Close
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let now = (self.latest.lock().unwrap().clone(), universal());
        let changed = now != self.shown;
        self.shown = now;
        changed
    }
}
