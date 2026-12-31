//! Volume utama dan volume tiap aplikasi yang sedang bersuara.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::modules::audio::{App, Command, Level, State, Worker};
use crate::platform;
use crate::render::{Face, Theme};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 300.0;
const PAD: f32 = 12.0;
const MASTER: f32 = 70.0;
const ROW: f32 = 34.0;
const FOOTER: f32 = 32.0;
const MOST_APPS: usize = 8;

const SETTINGS: u32 = 1;
/// Tiap baris punya tombol senyap di `(baris + 1) * STEP` dan penggeser di atasnya.
const STEP: u32 = 1000;
const SLIDER: u32 = 100;

pub struct AudioPanel {
    worker: Worker,
    state: State,
}

impl AudioPanel {
    pub fn new(worker: Worker) -> Self {
        worker.watch();
        let state = worker.state.lock().unwrap().clone();
        Self { worker, state }
    }

    fn apps(&self) -> &[App] {
        &self.state.apps[..self.state.apps.len().min(MOST_APPS)]
    }

    /// Tombol senyap, garis, dan angkanya. `line` adalah nomor baris; nol berarti volume utama.
    fn paint_slider(&self, p: &mut Painter, row: Area, line: u32, level: Level) {
        let theme = p.theme;
        let base = (line + 1) * STEP;
        let side = p.px(26.0);
        let mute = Area::new(row.x, row.y + (row.h - side) / 2.0, side, side);
        p.icon_button(if level.muted || level.percent == 0 { '\u{E74F}' } else { '\u{E767}' }, mute, base);
        let track = Area::new(row.x + side + p.px(10.0), row.y + row.h / 2.0 - p.px(2.0), row.w - side - p.px(54.0), p.px(4.0));
        let step = track.w / 101.0;
        let mut pointed = false;
        for k in 0..=100 {
            let part = Area::new(track.x + step * k as f32, row.y + p.px(2.0), step, row.h - p.px(4.0));
            pointed |= p.hit(part, base + SLIDER + k);
        }
        p.canvas.fill(track, track.h, theme.ink(0x2C));
        let filled = track.w * level.percent as f32 / 100.0;
        let ink = if level.muted { theme.ink(0x60) } else { p.accent() };
        p.canvas.fill(Area { w: filled.max(track.h), ..track }, track.h, ink);
        let radius = p.px(if pointed { 7.5 } else { 6.5 });
        let knob = Area::circle(track.x + filled, track.y + track.h / 2.0, radius);
        p.canvas.fill(knob, radius, if theme.is_light() { 0xFFFFFFFF } else { 0xFFF4F5F8 });
        p.canvas.fill(Area::circle(track.x + filled, track.y + track.h / 2.0, p.px(3.5)), p.px(3.5), ink);
        let text = Area { x: row.x + row.w - p.px(34.0), w: p.px(34.0), ..row };
        p.text((Face::Strong, 12.0), &level.percent.to_string(), text, theme.ink(if level.muted { 0x80 } else { 0xF0 }), DT_RIGHT);
    }
}

impl Panel for AudioPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let apps = self.apps().len() as f32;
        let list = if apps > 0.0 { apps * (ROW + 15.0) + 4.0 } else { 0.0 };
        (theme.px(WIDTH).round(), theme.px(MASTER + list + FOOTER).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), frame.y + p.px(10.0), frame.w - p.px(2.0 * PAD), p.px(18.0));
        match self.state.level {
            Some(level) => {
                p.text((Face::Text, 11.5), &self.state.device, column, theme.ink(0xA0), DT_LEFT);
                let row = Area { y: column.y + p.px(20.0), h: p.px(ROW), ..column };
                self.paint_slider(p, row, 0, level);
            }
            None => p.text((Face::Text, 12.5), "Tidak ada perangkat suara", Area { h: p.px(48.0), ..column }, theme.ink(0xA0), DT_CENTER),
        }
        let top = frame.y + p.px(MASTER);
        for (app, k) in self.apps().iter().zip(0..) {
            let y = top + p.px((ROW + 15.0) * k as f32);
            let name = Area { y, h: p.px(16.0), ..column };
            p.text((Face::Text, 11.5), &app.name, name, theme.ink(0xC8), DT_LEFT);
            self.paint_slider(p, Area { y: y + p.px(13.0), h: p.px(ROW - 2.0), ..column }, k + 1, app.level);
        }
        let row = Area { y: frame.y + frame.h - p.px(FOOTER - 3.0), h: p.px(23.0), ..column };
        let text = if self.apps().is_empty() { "Tidak ada aplikasi yang bersuara" } else { "" };
        p.text((Face::Text, 11.0), text, Area { w: row.w - p.px(94.0), ..row }, theme.ink(0x78), DT_LEFT);
        let button = Area { x: row.x + row.w - p.px(90.0), w: p.px(90.0), ..row };
        let accent = p.accent();
        p.button("Setelan suara", button, accent, SETTINGS);
    }

    fn click(&mut self, action: u32) -> Response {
        if action == SETTINGS {
            platform::open("ms-settings:sound", "");
            return Response::Close;
        }
        let (line, part) = (action / STEP - 1, action % STEP);
        let app = line.checked_sub(1).and_then(|k| self.apps().get(k as usize)).map(|a| a.name.clone());
        let value = part.checked_sub(SLIDER);
        match (line, app, value) {
            (0, _, Some(value)) => self.worker.send(Command::Set(value)),
            (0, _, None) => self.worker.send(Command::Mute),
            (_, Some(name), Some(value)) => {
                // Perubahan aplikasi langsung digambar, tanpa menunggu jawaban Windows.
                self.state.apps[line as usize - 1].level = Level { percent: value, muted: false };
                self.worker.send(Command::SetApp(name, value));
            }
            (_, Some(name), None) => {
                let level = &mut self.state.apps[line as usize - 1].level;
                level.muted = !level.muted;
                self.worker.send(Command::MuteApp(name, level.muted));
            }
            _ => {}
        }
        if line == 0 {
            self.state.level = self.worker.state.lock().unwrap().level;
        }
        Response::Stay
    }

    fn drags(&self, action: u32) -> bool {
        action >= STEP && action % STEP >= SLIDER
    }

    fn scroll(&mut self, pixels: f32) {
        self.worker.send(Command::Step(if pixels < 0.0 { 1 } else { -1 }));
        self.state.level = self.worker.state.lock().unwrap().level;
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        self.worker.watch();
        let state = self.worker.state.lock().unwrap().clone();
        std::mem::replace(&mut self.state, state.clone()) != state
    }
}
