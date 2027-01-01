//! Siapa yang sedang dan pernah memakai mikrofon atau kamera.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::modules::privacy::{Device, Use, Uses};
use crate::platform;
use crate::render::{Face, Theme};
use crate::store::{ago, universal};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 290.0;
const PAD: f32 = 12.0;
const HEADER: f32 = 38.0;
const ROW: f32 = 32.0;
const FOOTER: f32 = 34.0;
const MOST: usize = 7;
const GREEN: u32 = 0xFF1F_9D55;
const MICROPHONE: u32 = 1;
const CAMERA: u32 = 2;

pub struct PrivacyPanel {
    uses: Uses,
    shown: (Vec<Use>, i64),
}

impl PrivacyPanel {
    pub fn new(uses: Uses) -> Self {
        let shown = (uses.lock().unwrap().clone(), universal());
        Self { uses, shown }
    }

    fn rows(&self) -> &[Use] {
        &self.shown.0[..self.shown.0.len().min(MOST)]
    }
}

impl Panel for PrivacyPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let rows = self.rows().len().max(1) as f32;
        (theme.px(WIDTH).round(), theme.px(HEADER + rows * ROW + FOOTER).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), frame.y + p.px(10.0), frame.w - p.px(2.0 * PAD), p.px(20.0));
        let on = |device| self.shown.0.iter().any(|u| u.active && u.device == device);
        let title = match Device::ALL.map(on) {
            [true, true] => "Mikrofon dan kamera dipakai",
            [true, false] => "Mikrofon sedang dipakai",
            [false, true] => "Kamera sedang dipakai",
            _ => "Mikrofon dan kamera tidak dipakai",
        };
        p.text((Face::Strong, 13.5), title, column, theme.ink(0xFF), DT_LEFT);
        if self.rows().is_empty() {
            let text = "Belum ada yang pernah memakainya";
            p.text((Face::Text, 12.5), text, Area { y: frame.y + p.px(HEADER), h: p.px(ROW), ..column }, theme.ink(0xA0), DT_CENTER);
        }
        for (user, k) in self.rows().iter().zip(0..) {
            let row = Area { y: frame.y + p.px(HEADER + ROW * k as f32), h: p.px(ROW), ..column };
            let badge = Area::new(row.x, row.y + p.px(4.0), p.px(24.0), p.px(24.0));
            p.canvas.fill(badge, p.px(7.0), if user.active { GREEN } else { theme.ink(0x18) });
            p.icon(user.device.glyph(), 12.0, badge, if user.active { p.canvas.on(GREEN) } else { theme.ink(0xB0) });
            let left = badge.x + badge.w + p.px(10.0);
            let when = Area { x: row.x + row.w - p.px(96.0), w: p.px(96.0), ..row };
            p.text((Face::Strong, 12.5), &user.app, Area { x: left, w: when.x - left - p.px(6.0), ..row }, theme.ink(0xF0), DT_LEFT);
            let (text, ink) = if user.active { ("Sekarang".into(), GREEN) } else { (ago(self.shown.1 - user.since), theme.ink(0x98)) };
            p.text((Face::Text, 11.5), &text, when, ink, DT_RIGHT);
        }
        let accent = p.accent();
        let row = Area { y: frame.y + frame.h - p.px(FOOTER - 5.0), h: p.px(24.0), ..column };
        p.button("Izin mikrofon", Area { x: row.x - p.px(6.0), w: p.px(92.0), ..row }, accent, MICROPHONE);
        p.button("Izin kamera", Area { x: row.x + row.w - p.px(76.0), w: p.px(82.0), ..row }, accent, CAMERA);
    }

    fn click(&mut self, action: u32) -> Response {
        platform::open(if action == CAMERA { "ms-settings:privacy-webcam" } else { "ms-settings:privacy-microphone" }, "");
        Response::Close
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let now = (self.uses.lock().unwrap().clone(), universal());
        let changed = now != self.shown;
        self.shown = now;
        changed
    }
}
