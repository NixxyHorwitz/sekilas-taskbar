//! Tawaran memasang versi baru.

use super::menu::Command;
use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::install;
use crate::modules::Module;
use crate::render::{BRAND, Face, Theme};
use crate::update::{self, Release, Stage, VERSION};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT};

const WIDTH: f32 = 304.0;
const PAD: f32 = 14.0;
const HEADER: f32 = 58.0;
const BUTTON: f32 = 32.0;
const NOTE: (Face, f32) = (Face::Text, 12.0);

const APPLY: u32 = 1;
const LATER: u32 = 2;
const SKIP: u32 = 3;

#[derive(Default)]
pub struct UpdatePanel {
    pub(super) stage: Stage,
}

impl UpdatePanel {
    /// Tinggi tiap catatan rilis, yang bisa lebih dari satu baris.
    fn notes(&self, theme: &Theme) -> Vec<f32> {
        let width = theme.px(WIDTH - 2.0 * PAD - 14.0);
        let notes = self.stage.release().map_or(&[][..], |r: &Release| &r.notes);
        notes.iter().map(|note| theme.paragraph_height(NOTE.0, NOTE.1, note, width).ceil() + theme.px(5.0)).collect()
    }

    fn paint_button(&self, p: &mut Painter, a: Area, label: &str, main: bool, action: u32) {
        let hover = p.hit(a, action);
        let theme = p.theme;
        let (back, ink) = if main { (BRAND, 0xFFFFFFFF) } else { (theme.ink(if hover { 0x20 } else { 0x10 }), theme.ink(0xDC)) };
        p.canvas.fill(a, p.px(7.0), back);
        if main && hover {
            p.canvas.fill(a, p.px(7.0), 0x20FFFFFF);
        }
        p.text((if main { Face::Strong } else { Face::Text }, 12.5), label, a, ink, DT_CENTER);
    }
}

impl Panel for UpdatePanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let notes = self.notes(theme);
        let gap = if notes.is_empty() { 0.0 } else { theme.px(8.0) };
        let buttons = theme.px(2.0 * BUTTON + 6.0 + PAD);
        (theme.px(WIDTH).round(), (theme.px(HEADER) + notes.iter().sum::<f32>() + gap + buttons).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let column = Area { x: frame.x + p.px(PAD), w: frame.w - p.px(2.0 * PAD), ..frame };
        let mark = Area::new(column.x, frame.y + p.px(13.0), p.px(32.0), p.px(32.0));
        p.brand(mark, p.px(8.0));
        p.icon('\u{E896}', 16.0, mark, 0xFFFFFFFF);
        let left = mark.x + mark.w + p.px(11.0);
        let line = Area::new(left, mark.y - p.px(1.0), column.x + column.w - left, p.px(19.0));
        let version = self.stage.release().map_or(VERSION, |r| &r.version);
        p.text((Face::Strong, 14.0), &format!("Sekilas {version} tersedia"), line, theme.ink(0xFF), DT_LEFT);
        let below = Area { y: line.y + line.h, h: p.px(15.0), ..line };
        let (detail, ink) = match &self.stage {
            Stage::Failed(_, error) => (error.clone(), if theme.is_light() { 0xFFC93A31 } else { 0xFFFF7B72 }),
            _ => (format!("Yang terpasang sekarang {VERSION}"), theme.ink(0xA0)),
        };
        p.text((Face::Text, 11.5), &detail, below, ink, DT_LEFT);

        let mut y = frame.y + p.px(HEADER);
        let heights = self.notes(theme);
        if let Some(release) = self.stage.release() {
            for (note, h) in release.notes.iter().zip(heights) {
                let dot = Area::circle(column.x + p.px(4.0), y + p.px(8.0), p.px(2.0));
                p.canvas.fill(dot, p.px(2.0), p.accent());
                let a = Area::new(column.x + p.px(14.0), y, column.w - p.px(14.0), h);
                p.canvas.paragraph(theme.font(NOTE.0, NOTE.1), note, a, theme.ink(0xD8));
                y += h;
            }
        }

        let top = frame.y + frame.h - p.px(2.0 * BUTTON + 6.0 + PAD);
        let first = Area { y: top, h: p.px(BUTTON), ..column };
        if let Stage::Downloading(_, percent) = self.stage {
            p.canvas.fill(first, p.px(7.0), theme.ink(0x10));
            p.canvas.fill_until(first, p.px(7.0), BRAND, first.x + first.w * percent as f32 / 100.0);
            let text = if percent < 100 { format!("Mengunduh {percent}%") } else { "Memasang…".into() };
            p.text((Face::Strong, 12.5), &text, first, theme.ink(0xFF), DT_CENTER);
        } else {
            let label = match self.stage {
                _ if !install::is_installed_copy() => "Buka halaman unduhan",
                Stage::Failed(..) => "Coba lagi",
                _ => "Perbarui sekarang",
            };
            self.paint_button(p, first, label, true, APPLY);
        }
        let half = (column.w - p.px(6.0)) / 2.0;
        let second = Area { y: first.y + first.h + p.px(6.0), w: half, ..first };
        self.paint_button(p, second, "Nanti", false, LATER);
        self.paint_button(p, Area { x: second.x + half + p.px(6.0), ..second }, "Lewati versi ini", false, SKIP);
    }

    fn click(&mut self, action: u32) -> Response {
        match action {
            APPLY => Response::Run { command: Command::Update, close: false },
            SKIP => Response::Run { command: Command::SkipUpdate, close: true },
            _ => Response::Close,
        }
    }

    fn stays(&self) -> bool {
        true
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let stage = update::stage();
        // Pemeriksaan berkala tidak boleh mengosongkan tawaran yang sedang dibaca.
        if stage.release().is_none() || stage == self.stage {
            return false;
        }
        self.stage = stage;
        true
    }
}
