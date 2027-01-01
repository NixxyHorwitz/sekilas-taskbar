//! Semua tombol cepat dalam bentuk kotak-kotak.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::ActionsConfig;
use crate::modules::actions::{Shortcut, chosen, run};
use crate::render::{Face, Theme};
use windows::Win32::Graphics::Gdi::DT_CENTER;

const PAD: f32 = 10.0;
const TILE: (f32, f32) = (76.0, 72.0);
const COLUMNS: usize = 4;
const FOOTER: f32 = 32.0;
const EDIT: u32 = 1000;

pub struct ActionsPanel {
    cfg: ActionsConfig,
    all: Vec<Shortcut>,
}

impl ActionsPanel {
    pub fn new(cfg: ActionsConfig) -> Self {
        Self { all: chosen(&cfg), cfg }
    }
}

impl Panel for ActionsPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let columns = self.all.len().clamp(3, COLUMNS) as f32;
        let rows = self.all.len().div_ceil(COLUMNS).max(1) as f32;
        (theme.px(2.0 * PAD + columns * TILE.0).round(), theme.px(PAD + rows * TILE.1 + FOOTER).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        if self.all.is_empty() {
            let area = Area { h: p.px(TILE.1), y: frame.y + p.px(PAD), ..frame };
            p.text((Face::Text, 12.0), "Belum ada tombol", area, theme.ink(0x90), DT_CENTER);
        }
        for (shortcut, k) in self.all.iter().zip(0..) {
            let (row, column) = ((k as usize / COLUMNS) as f32, (k as usize % COLUMNS) as f32);
            let a = Area::new(frame.x + p.px(PAD + column * TILE.0), frame.y + p.px(PAD + row * TILE.1), p.px(TILE.0), p.px(TILE.1));
            if p.hit(a, k) {
                p.canvas.fill(a, p.px(8.0), theme.ink(0x14));
            }
            let badge = Area::circle(a.x + a.w / 2.0, a.y + p.px(26.0), p.px(16.0));
            p.canvas.fill(badge, p.px(9.0), 0xFF00_0000 | shortcut.color);
            p.icon(shortcut.glyph, 15.0, badge, p.canvas.on(0xFF00_0000 | shortcut.color));
            let name = Area { x: a.x + p.px(3.0), w: a.w - p.px(6.0), y: a.y + p.px(47.0), h: p.px(16.0) };
            p.text((Face::Text, 10.5), &shortcut.name, name, theme.ink(0xD0), DT_CENTER);
        }
        let button = Area::new(frame.x + frame.w - p.px(PAD + 80.0), frame.y + frame.h - p.px(FOOTER - 3.0), p.px(80.0), p.px(23.0));
        let accent = p.accent();
        p.button("Atur tombol", button, accent, EDIT);
    }

    fn click(&mut self, action: u32) -> Response {
        if action == EDIT {
            return Response::Settings("actions");
        }
        run(&self.cfg, action as usize);
        Response::Close
    }
}
