//! Peta taskbar: dua ruang kosong di taskbar asli, dengan modul yang bisa diseret.

use super::preview::BAR;
use super::style::{Palette, icon, text};
use super::{App, Page};
use crate::config::{Config, Position, Side};
use crate::layout::{Space, Spot};
use crate::lineup::Lineup;
use crate::modules::{self, Element};
use crate::paint::Coat;
use crate::render::Widths;
use std::time::{Duration, Instant};
use eframe::egui::{self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub fn taskbar_color(light: bool) -> Color32 {
    if light { Color32::from_rgb(0xEE, 0xEF, 0xF3) } else { Color32::from_rgb(0x1C, 0x1D, 0x20) }
}

/// Ruang kiri yang mulai lebih jauh dari ini berarti tombol Widget Windows sedang tampil.
const WINDOWS_WIDGET: i32 = 60;

/// Lama modul ditahan di atas modul lain sebelum keduanya digabung.
const HOLD: Duration = Duration::from_millis(450);

/// Satu ruang kosong di layar jendela ini.
struct Strip {
    side: Side,
    /// Bagian yang mewakili ruang kosongnya, tanpa ikon di ujung.
    rect: Rect,
    from: i32,
    /// Poin per piksel taskbar.
    scale: f32,
}

/// Tempat sebuah modul di peta, untuk yang digambar setelah modul yang sedang digeser.
fn home_of(spots: &[Option<Spot>], strips: &[Strip], index: usize) -> Option<Rect> {
    let spot = spots[index]?;
    let strip = strips.iter().find(|s| s.side == spot.side)?;
    let left = strip.rect.left() + (spot.x - strip.from) as f32 * strip.scale;
    Some(Rect::from_min_max(pos2(left, strip.rect.top() + 4.0), pos2(left + spot.width as f32 * strip.scale, strip.rect.bottom() - 4.0)))
}

impl App {
    /// Semua tingkat tampilan tiap modul, sama seperti yang dihitung widget.
    fn views(&self) -> Vec<Vec<Vec<Element>>> {
        (0..self.modules.len()).map(|index| modules::levels(&self.modules, index, &self.cfg)).collect()
    }

    fn with_lineup<R>(&mut self, views: &[Vec<Vec<Element>>], work: impl FnOnce(&Lineup, &mut Config) -> R) -> Option<R> {
        let bar = self.bar?;
        let ids: Vec<_> = self.modules.iter().map(|m| m.id()).collect();
        let theme = self.previews.theme(bar.dpi);
        let zooms = ids.iter().map(|id| self.cfg.display(id).scale());
        let widths: Vec<Vec<Widths>> =
            views.iter().zip(zooms).map(|(levels, zoom)| levels.iter().map(|v| theme.widths(v, zoom)).collect()).collect();
        let line = Lineup { ids: &ids, widths: &widths, space: bar.space, scale: bar.dpi as f32 / 96.0 };
        Some(work(&line, &mut self.cfg))
    }

    fn drop_module(&mut self, views: &[Vec<Vec<Element>>], spots: &[Option<Spot>], index: usize) {
        self.with_lineup(views, |line, cfg| line.drop_at(cfg, spots, index));
    }

    fn arrange(&mut self, views: &[Vec<Vec<Element>>]) -> Vec<Option<Spot>> {
        self.with_lineup(views, |line, cfg| line.arrange(cfg)).unwrap_or_else(|| vec![None; views.len()])
    }

    /// Sisi tempat modul ini sekarang berada.
    pub fn side_of(&mut self, index: usize) -> Side {
        let views = self.views();
        let saved = self.cfg.positions.get(self.modules[index].id()).map(|p| p.side);
        self.arrange(&views)[index].map(|s| s.side).or(saved).unwrap_or(Side::Right)
    }

    pub fn move_to(&mut self, index: usize, side: Side) {
        let views = self.views();
        let mut spots = self.arrange(&views);
        let id = self.modules[index].id();
        match (self.bar, spots[index]) {
            (Some(bar), Some(spot)) => {
                // Ditaruh di ujung yang paling dekat dengan tombol aplikasi, supaya tidak menggeser yang lain.
                let x = if side == Side::Left { bar.space.left.1 - spot.width } else { bar.space.right.0 };
                spots[index] = Some(Spot { side, x, ..spot });
                self.drop_module(&views, &spots, index);
            }
            _ => {
                self.cfg.positions.insert(id.into(), Position { side, offset: 0, attached: None });
            }
        }
    }

    pub fn taskbar_map(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let Some(bar) = self.bar else {
            super::style::note(ui, "Taskbar sedang dibaca…");
            return;
        };
        let views = self.views();
        let spots = self.arrange(&views);
        let Space { left, right } = bar.space;
        let points = 1.0 / ui.ctx().pixels_per_point();
        let ends = 74.0;
        let widest = (left.1 - left.0).max(right.1 - right.0).max(1) as f32;
        let scale = points.min((ui.available_width() - 2.0 * ends) / widest);
        let light = self.previews.light;
        let ink = if light { Color32::from_rgb(0x30, 0x32, 0x3A) } else { Color32::from_rgb(0xE4, 0xE6, 0xEE) };

        let mut strips = Vec::new();
        for (side, (from, to), title) in
            [(Side::Left, left, "Kiri tombol Start"), (Side::Right, right, "Dekat jam dan Wi-Fi")]
        {
            ui.label(egui::RichText::new(title).font(text(12.0)).color(p.dim));
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR * scale / points + 8.0), Sense::hover());
            ui.painter().rect_filled(rect, 8.0, taskbar_color(light));
            ui.painter().rect_stroke(rect, 8.0, Stroke::new(1.0_f32, p.line), StrokeKind::Inside);
            let width = (to - from) as f32 * scale;
            // Ruang kiri menempel ke tombol Start, ruang kanan menempel ke tray.
            let free = Rect::from_min_max(pos2(rect.right() - ends - width, rect.top()), pos2(rect.right() - ends, rect.bottom()));
            let glyphs: &[char] = if side == Side::Left { &[] } else { &['\u{E70E}', '\u{E701}', '\u{E767}'] };
            for (glyph, i) in glyphs.iter().zip(0..) {
                let at = pos2(free.right() + 16.0 + i as f32 * 21.0, rect.center().y);
                ui.painter().text(at, Align2::CENTER_CENTER, glyph, icon(14.0), ink.gamma_multiply(0.75));
            }
            if side == Side::Left {
                // Logo Start, supaya jelas ini sisi yang mana.
                for (dx, dy) in [(0.0, -9.0), (9.0, -9.0), (0.0, 0.0), (9.0, 0.0)] {
                    let pane = Rect::from_min_size(pos2(free.right() + 14.0 + dx, rect.center().y + dy + 0.5), vec2(8.0, 8.0));
                    ui.painter().rect_filled(pane, 1.0, Color32::from_rgb(0x4C, 0xB8, 0xF0));
                }
                // Cuaca bawaan Windows memakan tempat di ujung kiri.
                let taken = (free.left() - rect.left() - 16.0).min(from as f32 * scale);
                if from > WINDOWS_WIDGET && taken > 40.0 {
                    let block = Rect::from_min_size(pos2(free.left() - taken - 6.0, rect.top() + 8.0), vec2(taken, rect.height() - 16.0));
                    ui.painter().rect_filled(block, 6.0, ink.gamma_multiply(0.09));
                    let at = block.center();
                    ui.painter().with_clip_rect(block).text(at, Align2::CENTER_CENTER, "Cuaca Windows", text(12.0), ink.gamma_multiply(0.6));
                }
            }
            if side == Side::Right {
                for i in 0..2 {
                    let at = pos2(free.left() - 18.0 - i as f32 * 24.0, rect.center().y);
                    ui.painter().rect_filled(Rect::from_center_size(at, vec2(16.0, 16.0)), 4.0, ink.gamma_multiply(0.22));
                }
            }
            if width < 40.0 {
                ui.painter().text(rect.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, "Tidak ada ruang di sini", text(12.0), ink.gamma_multiply(0.6));
            }
            strips.push(Strip { side, rect: free, from, scale });
            ui.add_space(4.0);
        }

        let pointer = ui.ctx().pointer_interact_pos();
        let mut dropped = None;
        let mut target = None;
        let mut places = vec![None; spots.len()];
        for (index, spot) in spots.iter().enumerate() {
            let Some(spot) = *spot else { continue };
            let key = format!("map-{}", self.modules[index].id());
            let look = (bar.dpi, self.cfg.display(self.modules[index].id()).scale());
            let Some((texture, pixels)) = self.previews.widget(ui.ctx(), &key, &views[index][spot.level], &Coat::of(&self.cfg, self.modules[index].id()), look, Some(spot.width)) else { continue };
            let strip = strips.iter().find(|s| s.side == spot.side).unwrap();
            let size = pixels * scale;
            let home = Rect::from_min_size(
                pos2(strip.rect.left() + (spot.x - strip.from) as f32 * scale, strip.rect.center().y - size.y / 2.0),
                size,
            );
            let response = ui.interact(home, ui.id().with(("map", index)), Sense::click_and_drag());
            if response.drag_started() {
                let start = pointer.map_or(0.0, |at| at.x - home.left());
                self.drag = Some((index, start.clamp(0.0, size.x)));
            }
            let dragging = self.drag.filter(|d| d.0 == index);
            let mut at = home;
            if let (Some((_, grip)), Some(pointer)) = (dragging, pointer) {
                let near = |s: &&Strip| (s.rect.center().y - pointer.y).abs();
                let over = strips.iter().min_by(|a, b| near(a).total_cmp(&near(b))).unwrap();
                at = Rect::from_min_size(pos2(pointer.x - grip, over.rect.center().y - size.y / 2.0), size);
                ui.painter().rect_filled(home, 6.0, p.accent.gamma_multiply(0.12));
                let x = over.from + ((at.left() - over.rect.left()) / over.scale).round() as i32;
                let moved = Spot { side: over.side, x, ..spot };
                let mut now = spots.clone();
                now[index] = Some(moved);
                let found = self.with_lineup(&views, |line, _| (line.under(&now, index), line.over_container(&now, index)));
                let (over, container) = found.unwrap_or_default();
                if over != self.over.map(|o| o.0) {
                    self.over = over.map(|over| (over, Instant::now()));
                }
                // Laci langsung menerima, sedangkan modul lain harus ditahan sebentar.
                target = container.or(self.over.filter(|o| o.1.elapsed() >= HOLD).map(|o| o.0));
                ui.ctx().request_repaint_after(HOLD / 3);
                if response.drag_stopped() {
                    dropped = Some((index, moved));
                }
            }
            let lifted = dragging.is_some();
            if lifted || response.hovered() {
                ui.painter().rect_filled(at, 6.0, p.accent.gamma_multiply(if lifted { 0.3 } else { 0.14 }));
                ui.painter().rect_stroke(at, 6.0, Stroke::new(1.0_f32, p.accent), StrokeKind::Inside);
            }
            places[index] = Some(at);
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), at, whole, Color32::WHITE);
            let cursor = if lifted { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
            let response = response.on_hover_cursor(cursor);
            if response.clicked() {
                self.go(Page::Module(index));
            }
            if !lifted {
                response.on_hover_text(self.modules[index].name());
            }
        }
        if let Some(at) = target.and_then(|target: usize| places[target].or(home_of(&spots, &strips, target))) {
            ui.painter().rect_stroke(at, 6.0, Stroke::new(2.0_f32, p.accent), StrokeKind::Outside);
        }
        if let Some((index, spot)) = dropped {
            (self.drag, self.over) = (None, None);
            if let Some(target) = target {
                self.cfg.merge(self.modules[index].id(), self.modules[target].id());
            } else {
                let mut spots = spots.clone();
                spots[index] = Some(spot);
                self.drop_module(&views, &spots, index);
            }
        } else if !ui.ctx().input(|i| i.pointer.any_down()) {
            (self.drag, self.over) = (None, None);
        }

        if left.0 > WINDOWS_WIDGET {
            ui.horizontal(|ui| {
                super::style::note(ui, "Cuaca bawaan Windows masih memakai ruang di kiri.");
                if ui.link(egui::RichText::new("Matikan di setelan Windows").font(text(12.0))).clicked() {
                    crate::platform::open("ms-settings:taskbar", "");
                }
            });
        }
        let left_out: Vec<_> = (0..views.len())
            .filter(|&i| !views[i].is_empty() && spots[i].is_none())
            .map(|i| self.modules[i].name())
            .collect();
        if !left_out.is_empty() {
            let message = format!("Belum kebagian ruang: {}. Perkecil ukurannya, atau masukkan beberapa modul ke laci.", left_out.join(", "));
            ui.label(egui::RichText::new(message).font(text(12.0)).color(p.bad));
        }
    }
}
