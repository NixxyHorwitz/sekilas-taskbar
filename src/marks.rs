//! Gambar kecil yang mendampingi teks modul: cincin, kalender, jam jarum, dan sejenisnya.

use crate::canvas::{Area, Canvas};
use crate::modules::Mark;
use crate::render::{BRAND, Face, Theme};
use crate::sky::capsule;
use std::f32::consts::TAU;
use windows::Win32::Graphics::Gdi::DT_CENTER;

/// Sisi gambar yang berbentuk kotak atau lingkaran.
const SIZE: f32 = 32.0;
const FLIP: (f32, f32) = (25.0, 30.0);
const GRAPH: (f32, f32) = (46.0, 28.0);
const SLIDER: f32 = 52.0;
/// Titik tugas per baris.
const DOT_STEP: f32 = 8.0;
const MOST_DOTS: usize = 10;
/// Jumlah titik di grafik mulus.
pub const SAMPLES: usize = 30;

/// Jumlah titik yang terisi dan semuanya, setelah dikecilkan supaya muat.
fn dots(done: usize, total: usize) -> (usize, usize) {
    if total <= MOST_DOTS {
        return (done, total.max(1));
    }
    // Tugas yang tersisa selalu terlihat minimal satu titik kosong.
    ((done * MOST_DOTS / total).min(if done < total { MOST_DOTS - 1 } else { MOST_DOTS }), MOST_DOTS)
}

impl Theme {
    pub fn mark_width(&self, mark: &Mark) -> f32 {
        self.px(8.0
            + match mark {
                Mark::Flip(cards) => cards.len() as f32 * (FLIP.0 + 3.0) - 3.0,
                Mark::Dots { done, total } => match dots(*done, *total).1 {
                    count if count <= 4 => count as f32 * DOT_STEP,
                    count => count.div_ceil(2) as f32 * DOT_STEP,
                },
                Mark::Equalizer { .. } => 22.0,
                Mark::Check => 24.0,
                Mark::Meter(_) => 14.0,
                Mark::Graph { .. } => GRAPH.0,
                Mark::Slider { .. } => SLIDER,
                _ => SIZE,
            })
    }

    fn tint(&self, color: Option<u32>) -> u32 {
        color.map_or(self.accent(), |rgb| 0xFF00_0000 | rgb)
    }

    pub fn draw_mark(&self, canvas: &mut Canvas, a: Area, mark: &Mark, hover: bool) {
        let (cx, cy) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
        let square = Area::circle(cx, cy, self.px(SIZE / 2.0));
        match mark {
            Mark::Ring { level, text, glyph, color } => {
                let radius = self.px(15.0);
                canvas.ring((cx, cy), radius, self.px(3.0), 1.0, self.ink(0x30));
                canvas.ring((cx, cy), radius, self.px(3.0), *level, self.tint(*color));
                match glyph {
                    Some(glyph) => canvas.text(self.font(Face::Icon, 12.0), &glyph.to_string(), square, self.ink(0xF0), DT_CENTER),
                    None => {
                        let size = if text.chars().count() > 2 { 9.5 } else { 12.0 };
                        canvas.text(self.font(Face::Strong, size), text, square, self.ink(0xFF), DT_CENTER);
                    }
                }
            }
            Mark::Rings(rings) => {
                let thick = if rings.len() > 3 { 2.6 } else { 3.4 };
                for ((level, color), k) in rings.iter().zip(0..) {
                    let radius = self.px(16.0 - k as f32 * (thick + 1.0));
                    let color = 0xFF00_0000 | color;
                    canvas.ring((cx, cy), radius, self.px(thick), 1.0, color & 0x00FF_FFFF | 0x3000_0000);
                    canvas.ring((cx, cy), radius, self.px(thick), *level, color);
                }
            }
            Mark::Check => {
                let radius = self.px(9.0);
                if hover {
                    canvas.fill(Area::circle(cx, cy, radius), radius, BRAND);
                    canvas.text(self.font(Face::Icon, 10.0), "\u{E73E}", square, 0xFFFFFFFF, DT_CENTER);
                } else {
                    canvas.ring((cx, cy), radius, self.px(1.8), 1.0, self.accent());
                }
            }
            Mark::Dial { hour, minute } => {
                let radius = self.px(15.0);
                canvas.fill(Area::circle(cx, cy, radius), radius, self.ink(0x14));
                canvas.ring((cx, cy), radius, self.px(1.5), 1.0, self.ink(0x70));
                for k in 0..12 {
                    let (sin, cos) = (k as f32 / 12.0 * TAU).sin_cos();
                    let at = radius - self.px(3.6);
                    let dot = self.px(if k % 3 == 0 { 1.0 } else { 0.55 });
                    canvas.fill(Area::circle(cx + sin * at, cy - cos * at, dot), dot, self.ink(0xA0));
                }
                let minutes = f32::from(*hour % 12) * 60.0 + f32::from(*minute);
                let hands = [(minutes / 720.0, 7.0, 1.3, self.ink(0xFF)), (f32::from(*minute) / 60.0, 10.5, 0.9, self.accent())];
                for (turn, length, thick, color) in hands {
                    let (sin, cos) = (turn * TAU).sin_cos();
                    let (tip, thick) = ((cx + sin * self.px(length), cy - cos * self.px(length)), self.px(thick));
                    canvas.shape(square, (color, color), (0.0, 1.0), |x, y| capsule((x, y), (cx, cy), tip, thick));
                }
                canvas.fill(Area::circle(cx, cy, self.px(1.8)), self.px(1.8), self.accent());
            }
            Mark::Page { head, number, color } => {
                let page = Area::new(cx - self.px(15.0), cy - self.px(16.0), self.px(30.0), self.px(32.0));
                canvas.fill(page, self.px(6.0), if self.is_light() { 0xFFFFFFFF } else { 0xFFF1F3F8 });
                let band = Area { h: self.px(11.5), ..page };
                // Pita atas mengikuti lengkung sudut kertasnya.
                canvas.fill(Area { h: self.px(18.0), ..page }, self.px(6.0), 0xFF00_0000 | color);
                canvas.fill(Area { y: band.y + band.h, h: page.h - band.h, ..page }, self.px(6.0), 0xFFF6F7FB);
                canvas.fill(Area { y: band.y + band.h, h: self.px(8.0), ..page }, 0.0, 0xFFF6F7FB);
                canvas.text(self.font(Face::Strong, 7.5), head, band, canvas.on(0xFF00_0000 | color), DT_CENTER);
                let body = Area { y: page.y + band.h, h: page.h - band.h - 1.0, ..page };
                let size = if number.chars().count() > 3 { 10.0 } else if number.chars().count() > 2 { 12.0 } else { 15.0 };
                canvas.text(self.font(Face::Strong, size), number, body, 0xFF20242E, DT_CENTER);
            }
            Mark::Badge { glyph, color } => {
                let tile = Area::circle(cx, cy, self.px(15.0));
                let color = if color.is_none() { BRAND } else { self.tint(*color) };
                canvas.fill(tile, self.px(8.0), color);
                canvas.text(self.font(Face::Icon, 15.0), &glyph.to_string(), tile, canvas.on(color), DT_CENTER);
            }
            Mark::Flip(cards) => {
                for (k, text) in cards.iter().enumerate() {
                    let x = a.x + self.px(4.0 + k as f32 * (FLIP.0 + 3.0));
                    let card = Area::new(x, cy - self.px(FLIP.1 / 2.0), self.px(FLIP.0), self.px(FLIP.1));
                    self.folding(canvas, card, (k, text), |canvas, text| {
                        let color = if self.is_light() { 0xFF2B2E37 } else { 0xFF34363F };
                        canvas.fill(card, self.px(5.0), color);
                        canvas.fill(Area { y: cy, h: card.h / 2.0, ..card }, self.px(5.0), 0x14FFFFFF);
                        canvas.text(self.font(Face::Strong, 15.0), text, card, canvas.on(color), DT_CENTER);
                        canvas.fill(Area { y: cy.floor(), h: 1.0, ..card }, 0.0, 0x90000000);
                    });
                }
            }
            Mark::Dots { done, total } => {
                let (done, total) = dots(*done, *total);
                let columns = if total <= 4 { total } else { total.div_ceil(2) };
                let lines = total.div_ceil(columns);
                for k in 0..total {
                    let x = a.x + self.px(4.0 + DOT_STEP * ((k % columns) as f32 + 0.5));
                    let y = cy + self.px(DOT_STEP * 1.1 * ((k / columns) as f32 - (lines - 1) as f32 / 2.0));
                    if k < done {
                        canvas.fill(Area::circle(x, y, self.px(3.0)), self.px(3.0), self.accent());
                    } else {
                        canvas.ring((x, y), self.px(3.0), self.px(1.2), 1.0, self.ink(0x90));
                    }
                }
            }
            Mark::Note(text) => {
                let paper = Area::circle(cx, cy, self.px(14.5));
                canvas.gradient(paper, self.px(4.0), (0xFFFFE08A, 0xFFFFC94D), (paper.y, paper.y + paper.h));
                let tape = Area::new(cx - self.px(5.0), paper.y - self.px(1.5), self.px(10.0), self.px(4.0));
                canvas.fill(tape, 1.0, 0x90FFFFFF);
                let size = if text.chars().count() > 2 { 11.0 } else { 15.0 };
                canvas.text(self.font(Face::Strong, size), text, paper, 0xFF4A3608, DT_CENTER);
            }
            Mark::Equalizer { playing } => {
                for k in 0..4 {
                    // Tiap batang punya irama sendiri supaya tidak terlihat berulang.
                    let pace = [1.0, 1.6, 1.25, 0.8][k];
                    let wave = (self.beat * pace + k as f32 * 1.7).sin() * (self.beat * 0.6 * pace + k as f32).cos();
                    let tall = if *playing { 0.3 + 0.7 * wave.abs() } else { 0.18 };
                    let (width, height) = (self.px(3.6), self.px(22.0) * tall);
                    let x = a.x + self.px(4.0 + 6.0 * k as f32);
                    let color = if *playing { self.accent() } else { self.ink(0x80) };
                    canvas.fill(Area::new(x, cy + self.px(11.0) - height, width, height), width / 2.0, color);
                }
            }
            Mark::Disc { cover, progress, playing } => {
                let radius = self.px(16.0);
                canvas.ring((cx, cy), radius, self.px(2.2), 1.0, self.ink(0x30));
                if let Some(progress) = progress {
                    canvas.ring((cx, cy), radius, self.px(2.2), *progress, 0xFF2F80FF);
                }
                let inner = self.px(12.6);
                let disc = Area::circle(cx, cy, inner);
                match cover {
                    Some(cover) => canvas.picture(disc, inner, &cover.small),
                    None => canvas.fill(disc, inner, BRAND),
                }
                if *playing {
                    canvas.fill(Area::circle(cx, cy, self.px(3.4)), self.px(3.4), 0xE0141519);
                    canvas.fill(Area::circle(cx, cy, self.px(1.2)), self.px(1.2), 0xC0FFFFFF);
                } else {
                    canvas.fill(disc, inner, 0x90000000);
                    canvas.text(self.font(Face::Icon, 10.0), "\u{E769}", square, 0xFFFFFFFF, DT_CENTER);
                }
            }
            Mark::Meter(levels) => {
                let height = self.px(28.0);
                for ((level, color), k) in levels.iter().zip([0xFF2ED3B7, 0xFFFFA24D]).zip(0..) {
                    let bar = Area::new(a.x + self.px(4.0 + 8.0 * k as f32), cy - height / 2.0, self.px(5.0), height);
                    canvas.fill(bar, bar.w / 2.0, self.ink(0x28));
                    let tall = (height * level.clamp(0.0, 1.0)).max(bar.w);
                    canvas.fill(Area { y: bar.y + height - tall, h: tall, ..bar }, bar.w / 2.0, color);
                }
            }
            Mark::Graph { history, color } => {
                let frame = Area::new(a.x + self.px(4.0), cy - self.px(GRAPH.1 / 2.0), self.px(GRAPH.0), self.px(GRAPH.1));
                self.curve(canvas, frame, history, SAMPLES, self.tint(*color));
            }
            Mark::Slider { level, on } => {
                let line = Area::new(a.x + self.px(4.0), cy - self.px(2.5), self.px(SLIDER), self.px(5.0));
                canvas.fill(line, line.h, self.ink(0x30));
                let color = if *on { self.accent() } else { self.ink(0x70) };
                let filled = line.w * level.clamp(0.0, 1.0);
                canvas.fill(Area { w: filled.max(line.h), ..line }, line.h, color);
                canvas.fill(Area::circle(line.x + filled.clamp(self.px(5.0), line.w - self.px(5.0)), cy, self.px(5.0)), self.px(5.0), self.ink(0xFF));
            }
        }
    }

    /// Garis mulus dengan isi yang memudar ke bawah. `slots` adalah jumlah sampel selebar bingkai.
    pub fn curve(&self, canvas: &mut Canvas, frame: Area, history: &[f32], slots: usize, color: u32) {
        canvas.fill(frame, self.px(4.0), self.ink(0x10));
        let shown = &history[history.len().saturating_sub(slots)..];
        if shown.len() < 2 {
            return;
        }
        let step = frame.w / (slots - 1) as f32;
        let from = frame.x + frame.w - step * (shown.len() - 1) as f32;
        // Garis di nilai nol dan seratus tidak boleh terpotong tepi bingkai.
        let inset = self.px(1.5);
        let height_at = |x: f32| {
            let at = ((x - from) / step).clamp(0.0, (shown.len() - 1) as f32);
            let (k, t) = (at as usize, at.fract());
            let next = shown[(k + 1).min(shown.len() - 1)];
            // Peralihan lembut antar sampel.
            let level = shown[k] + (next - shown[k]) * t * t * (3.0 - 2.0 * t);
            frame.y + frame.h - inset - (frame.h - 2.0 * inset) * level.clamp(0.0, 1.0)
        };
        let area = Area::new(from.max(frame.x), frame.y, frame.x + frame.w - from.max(frame.x), frame.h);
        let weak = color & 0x00FF_FFFF;
        canvas.shape(area, (weak | 0x7000_0000, weak | 0x1000_0000), (frame.y, frame.y + frame.h), |x, y| {
            (height_at(x) - y).max(y - frame.y - frame.h)
        });
        let half = self.px(0.8);
        canvas.shape(area, (color, color), (0.0, 1.0), |x, y| {
            let slope = height_at(x + 0.5) - height_at(x - 0.5);
            (y - height_at(x)).abs() / (1.0 + slope * slope).sqrt() - half
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_tasks_still_show_what_is_left() {
        assert_eq!(dots(2, 5), (2, 5));
        assert_eq!(dots(0, 0), (0, 1));
        assert_eq!(dots(39, 40), (9, 10));
        assert_eq!(dots(40, 40), (10, 10));
    }
}
