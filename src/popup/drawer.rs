//! Isi laci: modul-modul yang digabung, tampil lengkap dan tetap bisa diklik.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::{self, Detail, Element, Module};
use crate::paint::Coat;
use crate::render::{Face, Theme};
use crate::touch::Touched;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT};

const WIDTH: f32 = 336.0;
const PAD: f32 = 12.0;
const HEADER: f32 = 40.0;
const TILE: f32 = 50.0;
const GAP: f32 = 6.0;
/// Jarak isi ke tepi kotaknya.
const INSET: f32 = 6.0;

const EDIT: u32 = 1;
/// Aksi di atas ini berarti `(kotak + 1) * TILE_STEP + aksi modul`.
const TILE_STEP: u32 = 10_000;

struct Tile {
    module: usize,
    elements: Vec<Element>,
    coat: Coat,
}

pub struct DrawerPanel {
    /// Laci yang mana.
    id: &'static str,
    tiles: Vec<Tile>,
}

/// Membagi kotak ke baris-baris, lalu melebarkannya sampai barisnya penuh.
/// Hasilnya baris, letak, dan lebar tiap kotak.
pub fn flow(natural: &[f32], width: f32, gap: f32) -> Vec<(usize, f32, f32)> {
    let mut rows: Vec<Vec<f32>> = Vec::new();
    for &wanted in natural {
        let wanted = wanted.min(width);
        match rows.last_mut() {
            Some(row) if row.iter().map(|w| w + gap).sum::<f32>() + wanted <= width => row.push(wanted),
            _ => rows.push(vec![wanted]),
        }
    }
    let mut placed = Vec::with_capacity(natural.len());
    for (row, line) in rows.into_iter().zip(0..) {
        let spare = width - row.iter().sum::<f32>() - gap * (row.len() - 1) as f32;
        let share = spare / row.len() as f32;
        let mut x = 0.0;
        for wanted in row {
            placed.push((line, x, wanted + share));
            x += wanted + share + gap;
        }
    }
    placed
}

impl DrawerPanel {
    pub fn new(id: &'static str) -> Self {
        Self { id, tiles: Vec::new() }
    }

    fn places(&self, theme: &Theme) -> Vec<(usize, f32, f32)> {
        let natural: Vec<_> = self
            .tiles
            .iter()
            .map(|t| {
                // Lagu selalu mendapat satu baris penuh supaya judulnya terbaca.
                let wide = t.elements.iter().any(|e| matches!(e, Element::Song { .. }));
                if wide { f32::MAX } else { theme.widths(&t.elements, 1.0).ideal as f32 + theme.px(2.0 * INSET) }
            })
            .collect();
        flow(&natural, theme.px(WIDTH - 2.0 * PAD), theme.px(GAP))
    }
}

impl Panel for DrawerPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let rows = self.places(theme).last().map_or(1, |p| p.0 + 1) as f32;
        (theme.px(WIDTH).round(), theme.px(HEADER + rows * (TILE + GAP) - GAP + PAD).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let row = Area::new(frame.x + p.px(PAD + 2.0), frame.y + p.px(6.0), frame.w - p.px(2.0 * PAD), p.px(HEADER - 10.0));
        p.text((Face::Strong, 13.0), modules::drawer::name(self.id), row, theme.ink(0xF0), DT_LEFT);
        let button = Area { x: row.x + row.w - p.px(58.0), y: row.y + p.px(3.0), w: p.px(58.0), h: p.px(24.0) };
        let accent = p.accent();
        p.button("Atur isi", button, accent, EDIT);

        let top = frame.y + p.px(HEADER);
        if self.tiles.is_empty() {
            let area = Area::new(row.x, top, row.w, p.px(TILE));
            p.text((Face::Text, 12.0), "Seret modul ke atas laci, atau klik Atur isi", area, theme.ink(0x90), DT_CENTER);
        }
        for ((tile, (line, x, width)), k) in self.tiles.iter().zip(self.places(theme)).zip(1..) {
            let a = Area::new(frame.x + p.px(PAD) + x, top + p.px((TILE + GAP) * line as f32), width, p.px(TILE));
            p.canvas.fill(a, p.px(8.0), theme.ink(0x0E));
            // Sisa kotak di luar isi modul tetap milik modul itu, untuk klik kanan.
            p.hits.push((a, k * TILE_STEP + TILE_STEP - 1));
            let widths = theme.widths(&tile.elements, 1.0);
            let room = a.w - p.px(2.0 * INSET);
            let stretches = tile.elements.iter().any(Element::stretches);
            let inner = if stretches { room } else { room.min(widths.ideal as f32) };
            let inside = Area { x: a.x + (a.w - inner) / 2.0, w: inner, ..a };
            let hover = p.hover.and_then(|h| (h / TILE_STEP == k).then_some(h % TILE_STEP));
            let touched = p.touched.filter(|t| t.action / TILE_STEP == k);
            theme.touch.set(touched.map(|t| Touched { action: t.action % TILE_STEP, ..t }));
            let own = std::mem::take(&mut p.canvas.dyes);
            tile.coat.wear(theme, p.canvas);
            let hits = theme.draw_row(p.canvas, &tile.elements, inside, 1.0, hover);
            theme.touch.set(None);
            Coat::default().wear(theme, p.canvas);
            p.canvas.dyes = own;
            for hit in hits {
                if Element::is_key(&tile.elements, hit.action) {
                    p.keys.push(k * TILE_STEP + hit.action);
                }
                let area = Area { x: hit.left as f32, w: (hit.right - hit.left) as f32, ..a };
                p.hits.push((area, k * TILE_STEP + hit.action));
            }
        }
    }

    fn click(&mut self, action: u32) -> Response {
        if action == EDIT {
            return Response::Settings(self.id);
        }
        match self.module_at(action) {
            Some(module) if action % TILE_STEP != TILE_STEP - 1 => Response::Press(module, action % TILE_STEP),
            _ => Response::Stay,
        }
    }

    fn module_at(&self, action: u32) -> Option<usize> {
        let tile = (action / TILE_STEP).checked_sub(1)?;
        self.tiles.get(tile as usize).map(|t| t.module)
    }

    fn refresh(&mut self, modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        let shown = modules::drawer::contents(modules, cfg, self.id).into_iter().map(|module| {
            let mut elements = modules[module].view(cfg, Detail::Full);
            elements.retain(|e| !matches!(e, Element::Back { .. }));
            for element in &mut elements {
                // Kotak laci sudah menjadi latarnya.
                match element {
                    Element::Song { card, .. } => *card = false,
                    Element::Gauge { look, .. } | Element::Fan { look, .. } => look.card = false,
                    _ => {}
                }
            }
            Tile { module, elements, coat: Coat::of(cfg, modules[module].id()) }
        });
        let tiles: Vec<_> = shown.filter(|t| !t.elements.is_empty()).collect();
        let same = tiles.len() == self.tiles.len()
            && tiles.iter().zip(&self.tiles).all(|(a, b)| a.module == b.module && a.elements == b.elements && a.coat == b.coat);
        self.tiles = tiles;
        !same
    }

    fn pace(&self) -> Option<u32> {
        self.tiles.iter().flat_map(|t| &t.elements).filter_map(Element::pace).min()
    }

    fn spin(&self) -> Option<f32> {
        self.tiles.iter().flat_map(|t| &t.elements).find_map(Element::spin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_filled_to_the_edge() {
        let placed = flow(&[100.0, 100.0, 150.0, f32::MAX, 80.0], 300.0, 6.0);
        assert_eq!(placed.iter().map(|p| p.0).collect::<Vec<_>>(), [0, 0, 1, 2, 3]);
        assert_eq!(placed[0], (0, 0.0, 147.0));
        assert_eq!(placed[1], (0, 153.0, 147.0));
        assert!(placed[2..].iter().all(|&(_, x, width)| (x, width) == (0.0, 300.0)));
        assert!(flow(&[], 300.0, 6.0).is_empty());
    }
}
