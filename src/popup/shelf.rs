//! Isi rak: lepas apa saja di sini, lalu seret keluar ke aplikasi mana pun.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::shelf::ID;
use crate::modules::{Module, glyph};
use crate::platform;
use crate::render::{Face, Theme};
use crate::shelf::{Item, Job, Kind, Shelf, folder};
use std::collections::HashSet;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const CLOSE: u32 = 1;
const SETTINGS: u32 = 2;
const ALL: u32 = 3;
const COPY: u32 = 4;
const OPEN: u32 = 5;
const REMOVE: u32 = 6;
const UNDO: u32 = 7;
/// Id di atas ini berarti `TILES + nomor * 2`, ditambah satu untuk tombol hapusnya.
const TILES: u32 = 1000;

// Ukuran pada skala 100%.
const WIDTH: f32 = 312.0;
const PAD: f32 = 10.0;
const HEAD: f32 = 40.0;
const FOOT: f32 = 40.0;
const EMPTY: f32 = 128.0;
const COLUMNS: usize = 3;
const TILE: f32 = 92.0;
const GAP: f32 = 6.0;
/// Baris yang terlihat tanpa menggulir.
const ROWS: f32 = 3.4;

pub struct ShelfPanel {
    shelf: Shelf,
    stays: bool,
    items: Vec<Item>,
    chosen: HashSet<u64>,
    asked: HashSet<u64>,
    version: u64,
    scroll: f32,
    overflow: f32,
}

/// Ikon untuk isi yang tidak punya gambar.
fn icon(item: &Item) -> char {
    match item.kind {
        Kind::File => '\u{E8A5}',
        Kind::Folder => '\u{E8B7}',
        Kind::Picture => '\u{EB9F}',
        Kind::Text => '\u{E8D2}',
        Kind::Link => '\u{E71B}',
    }
}

impl ShelfPanel {
    pub fn new(shelf: Shelf, stays: bool) -> Self {
        shelf.send(Job::Check);
        let mut panel = Self { shelf, stays, items: Vec::new(), chosen: HashSet::new(), asked: HashSet::new(), version: u64::MAX, scroll: 0.0, overflow: 0.0 };
        panel.sync();
        panel
    }

    #[cfg(test)]
    pub fn example(count: usize, over: bool) -> Self {
        let item = |id, kind, name: &str, path: &str, text: &str| Item { id, kind, name: name.into(), path: path.into(), text: text.into(), ..Item::default() };
        let shelf = Shelf::default();
        {
            let mut rack = shelf.rack.lock().unwrap();
            rack.items = vec![
                item(7, Kind::Picture, "kucing lucu.png", "kucing.png", ""),
                item(6, Kind::File, "Laporan keuangan kuartal empat.xlsx", "C:\\a.xlsx", ""),
                item(5, Kind::Text, "Jangan lupa kirim revisi", "", "Jangan lupa kirim revisi ke klien sebelum jam tiga sore, termasuk logo barunya"),
                item(4, Kind::Link, "github.com/sekilas", "", "https://github.com/sekilas"),
                item(3, Kind::Folder, "Aset desain", "C:\\b", ""),
                item(2, Kind::File, "hilang.pdf", "C:\\c.pdf", ""),
                item(1, Kind::File, "arsip.zip", "C:\\d.zip", ""),
            ];
            rack.items.truncate(count);
            (rack.over, rack.busy) = (over, usize::from(over));
            rack.gone.insert(2);
            let pixels = (0..64 * 40).map(|k| 0xFF00_0000 | (k % 64 * 4) << 16 | 0x6000 | k / 64 * 6).collect();
            rack.pictures.insert(7, Some(std::sync::Arc::new(crate::cover::Picture { side: 64, pixels })));
        }
        let mut panel = Self::new(shelf, true);
        panel.chosen.insert(6);
        panel
    }

    /// `true` berarti ada yang berubah.
    fn sync(&mut self) -> bool {
        let rack = self.shelf.rack.lock().unwrap();
        if rack.version == self.version {
            return false;
        }
        self.version = rack.version;
        self.items = rack.items.clone();
        self.chosen.retain(|id| rack.items.iter().any(|i| i.id == *id));
        true
    }

    /// Yang dipilih, atau semuanya kalau tidak ada yang dipilih.
    fn picked(&self) -> Vec<u64> {
        let any = !self.chosen.is_empty();
        self.items.iter().filter(|i| !any || self.chosen.contains(&i.id)).map(|i| i.id).collect()
    }

    fn rows(&self) -> usize {
        self.items.len().div_ceil(COLUMNS)
    }

    fn body(&self) -> f32 {
        if self.items.is_empty() { EMPTY } else { (self.rows() as f32).min(ROWS) * (TILE + GAP) }
    }

    fn foot(&self) -> f32 {
        let undo = !self.shelf.rack.lock().unwrap().removed.is_empty();
        if self.items.is_empty() && !undo { PAD - GAP } else { FOOT }
    }

    fn paint_tile(&mut self, p: &mut Painter, a: Area, index: usize) {
        let theme = p.theme;
        let item = self.items[index].clone();
        let (base, chosen) = (TILES + index as u32 * 2, self.chosen.contains(&item.id));
        let hover = p.hit(a, base) || p.hover == Some(base + 1);
        if chosen {
            let accent = p.accent();
            p.canvas.fill(a, p.px(8.0), accent);
            let edge = p.px(1.5);
            let back = p.back();
            p.canvas.fill(Area::new(a.x + edge, a.y + edge, a.w - 2.0 * edge, a.h - 2.0 * edge), p.px(7.0), back);
        }
        p.canvas.fill(a, p.px(8.0), theme.ink(if hover { 0x1A } else { 0x0E }));
        let view = Area::new(a.x + p.px(6.0), a.y + p.px(6.0), a.w - p.px(12.0), p.px(54.0));
        let (picture, gone) = {
            let rack = self.shelf.rack.lock().unwrap();
            (rack.pictures.get(&item.id).cloned(), rack.gone.contains(&item.id))
        };
        match picture {
            Some(Some(picture)) if !gone => {
                let (w, h) = (picture.side as f32, picture.pixels.len() as f32 / picture.side.max(1) as f32);
                let scale = (view.w / w).min(view.h / h).min(1.0);
                let (w, h) = ((w * scale).round(), (h * scale).round());
                let place = Area::new((view.x + (view.w - w) / 2.0).round(), (view.y + (view.h - h) / 2.0).round(), w, h);
                p.canvas.picture(place, if item.kind == Kind::Picture { p.px(4.0) } else { 0.0 }, &picture);
            }
            _ if item.kind == Kind::Text => {
                let words: String = item.text.split_whitespace().take(20).collect::<Vec<_>>().join(" ").chars().take(90).collect();
                p.canvas.paragraph(theme.font(Face::Text, 10.0), &words, view, theme.ink(0xC0));
            }
            found => {
                p.icon(icon(&item), 24.0, view, theme.ink(if gone { 0x50 } else { 0xB0 }));
                if found.is_none() && item.has_file() && !gone && self.asked.insert(item.id) {
                    self.shelf.send(Job::Picture(item.id, view.h as u32));
                }
            }
        }
        let label = Area::new(a.x + p.px(6.0), a.y + p.px(61.5), a.w - p.px(12.0), p.px(15.0));
        p.text((Face::Text, 11.0), &item.name, label, theme.ink(if gone { 0x80 } else { 0xEC }), DT_CENTER);
        let kind = match item.kind {
            _ if gone => "Tidak ditemukan",
            Kind::File => "File",
            Kind::Folder => "Folder",
            Kind::Picture => "Gambar",
            Kind::Text => "Teks",
            Kind::Link => "Tautan",
        };
        let ink = if gone { 0xFFE0443A } else { theme.ink(0x80) };
        p.text((Face::Text, 9.5), kind, Area { y: label.y + p.px(14.5), h: p.px(12.0), ..label }, ink, DT_CENTER);
        if hover {
            let side = p.px(20.0);
            let corner = Area::new(a.x + a.w - side - p.px(3.0), a.y + p.px(3.0), side, side);
            p.canvas.fill(corner, p.px(5.0), if theme.is_light() { 0xFFE2E2E6 } else { 0xFF3A3B43 });
            p.icon_button('\u{E711}', corner, base + 1);
        }
    }
}

impl Panel for ShelfPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        (theme.px(WIDTH).round(), theme.px(HEAD + self.body() + self.foot()).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let (over, busy, problem, undo) = {
            let rack = self.shelf.rack.lock().unwrap();
            (rack.over, rack.busy, rack.problem.clone(), rack.removed.len())
        };
        let row = Area::new(frame.x + p.px(PAD + 2.0), frame.y + p.px(9.0), frame.w - p.px(2.0 * PAD + 2.0), p.px(22.0));
        p.icon(glyph(ID), 14.0, Area { w: p.px(18.0), ..row }, theme.ink(0xD0));
        p.text((Face::Strong, 13.5), "Rak file", Area { x: row.x + p.px(26.0), w: p.px(90.0), ..row }, theme.ink(0xFF), DT_LEFT);
        let side = p.px(22.0);
        p.icon_button('\u{E711}', Area::new(row.x + row.w - side, row.y, side, side), CLOSE);
        p.icon_button('\u{E713}', Area::new(row.x + row.w - 2.0 * side - p.px(2.0), row.y, side, side), SETTINGS);
        let (text, ink) = match (&problem, busy, self.chosen.len()) {
            (Some(problem), ..) => (problem.clone(), 0xFFE0443A),
            (_, 1.., _) => ("Menyimpan…".into(), theme.ink(0x98)),
            (_, _, 0) => (format!("{} isi", self.items.len()), theme.ink(0x90)),
            (_, _, n) => (format!("{n} dipilih"), theme.ink(0xC0)),
        };
        let count = Area { x: row.x + p.px(90.0), w: row.w - 2.0 * side - p.px(98.0), ..row };
        p.text((Face::Text, 11.5), &text, count, ink, DT_RIGHT);

        let list = Area::new(frame.x + p.px(PAD), frame.y + p.px(HEAD), frame.w - p.px(2.0 * PAD), p.px(self.body()) - p.px(GAP));
        if self.items.is_empty() {
            p.canvas.fill(list, p.px(10.0), theme.ink(if over { 0x20 } else { 0x0B }));
            let accent = p.accent();
            p.icon(if over { '\u{E896}' } else { glyph(ID) }, 26.0, Area { y: list.y + p.px(18.0), h: p.px(36.0), ..list }, if over { accent } else { theme.ink(0x90) });
            let line = Area { y: list.y + p.px(60.0), h: p.px(18.0), ..list };
            p.text((Face::Strong, 12.5), if over { "Lepas di sini" } else { "Seret apa saja ke sini" }, line, theme.ink(0xD8), DT_CENTER);
            p.text((Face::Text, 11.0), "File, folder, foto dari web, tautan, atau teks", Area { y: line.y + p.px(18.0), ..line }, theme.ink(0x88), DT_CENTER);
        } else {
            let (tile, gap) = (p.px(TILE), p.px(GAP));
            let wide = (list.w - gap * (COLUMNS as f32 - 1.0)) / COLUMNS as f32;
            self.overflow = (self.rows() as f32 * (tile + gap) - gap - list.h).max(0.0);
            self.scroll = self.scroll.clamp(0.0, self.overflow).round();
            p.clip(Some(list));
            for index in 0..self.items.len() {
                let a = Area::new(
                    list.x + (index % COLUMNS) as f32 * (wide + gap),
                    list.y + (index / COLUMNS) as f32 * (tile + gap) - self.scroll,
                    wide,
                    tile,
                );
                if a.y + a.h > list.y && a.y < list.y + list.h {
                    self.paint_tile(p, a, index);
                }
            }
            p.clip(None);
            if self.overflow > 0.0 {
                let tall = (list.h * list.h / (list.h + self.overflow)).max(p.px(24.0));
                let thumb = Area::new(frame.x + frame.w - p.px(6.0), list.y + (list.h - tall) * self.scroll / self.overflow, p.px(3.0), tall);
                p.canvas.fill(thumb, thumb.w, theme.ink(0x40));
            }
            if over {
                let back = p.back() & 0xFF_FFFF | 0xD8_00_0000;
                p.canvas.fill(list, p.px(10.0), back);
                let accent = p.accent();
                p.icon('\u{E896}', 26.0, Area { h: list.h - p.px(18.0), ..list }, accent);
                p.text((Face::Strong, 12.5), "Lepas di sini", Area { y: list.y + p.px(30.0), ..list }, theme.ink(0xE0), DT_CENTER);
            }
        }

        let foot = Area::new(frame.x + p.px(PAD), frame.y + frame.h - p.px(FOOT - 4.0), frame.w - p.px(2.0 * PAD), p.px(28.0));
        let accent = p.accent();
        let mut x = foot.x;
        if !self.items.is_empty() {
            let text = if self.chosen.is_empty() { "Seret semua" } else { "Seret pilihan" };
            let handle = Area { w: p.px(112.0), ..foot };
            let hover = p.hit(handle, ALL);
            p.canvas.fill(handle, p.px(7.0), theme.ink(if hover { 0x26 } else { 0x16 }));
            p.icon('\u{E7C2}', 11.0, Area { w: p.px(28.0), ..handle }, accent);
            p.text((Face::Strong, 11.5), text, Area { x: handle.x + p.px(28.0), w: handle.w - p.px(32.0), ..handle }, theme.ink(0xF0), DT_LEFT);
            x = foot.x + foot.w - p.px(3.0 * 30.0);
            for (k, (glyph, action)) in [('\u{E8C8}', COPY), ('\u{E8A7}', OPEN), ('\u{E74D}', REMOVE)].into_iter().enumerate() {
                p.icon_button(glyph, Area { x: x + p.px(30.0 * k as f32), w: p.px(28.0), ..foot }, action);
            }
        }
        if undo > 0 {
            let button = if self.items.is_empty() { Area { w: p.px(140.0), ..foot } } else { Area { x: x - p.px(78.0), w: p.px(76.0), ..foot } };
            p.button(if self.items.is_empty() { "Kembalikan isinya" } else { "Kembalikan" }, button, accent, UNDO);
        }
    }

    fn click(&mut self, action: u32) -> Response {
        match action {
            CLOSE => return Response::Close,
            SETTINGS => return Response::Settings(ID),
            COPY => self.shelf.send(Job::Copy(self.picked())),
            OPEN => {
                let picked = self.picked();
                // Membuka belasan file sekaligus hampir pasti tidak sengaja.
                for item in self.items.iter().filter(|i| picked.contains(&i.id)).take(5) {
                    match item.kind {
                        Kind::Text => self.shelf.send(Job::Copy(vec![item.id])),
                        Kind::Link => platform::open(&item.text, ""),
                        _ => platform::open(&item.place(&folder()).display().to_string(), ""),
                    }
                }
            }
            REMOVE => self.shelf.send(Job::Remove(self.picked())),
            UNDO => self.shelf.send(Job::Undo),
            ALL => {}
            action if action >= TILES => {
                let Some(id) = self.items.get((action - TILES) as usize / 2).map(|i| i.id) else { return Response::Stay };
                if action % 2 == 1 {
                    self.shelf.send(Job::Remove(vec![id]));
                } else if !self.chosen.remove(&id) {
                    self.chosen.insert(id);
                }
            }
            _ => {}
        }
        Response::Stay
    }

    fn scroll(&mut self, pixels: f32) {
        self.scroll = (self.scroll + pixels).clamp(0.0, self.overflow);
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        self.sync()
    }

    fn catches(&self) -> bool {
        true
    }

    fn sticky(&self) -> bool {
        self.stays
    }

    fn lifts(&self, action: u32) -> Vec<Item> {
        let all = || self.items.iter().filter(|i| self.chosen.is_empty() || self.chosen.contains(&i.id)).cloned().collect();
        match action {
            ALL => all(),
            action if action >= TILES && action % 2 == 0 => match self.items.get((action - TILES) as usize / 2) {
                Some(item) if self.chosen.contains(&item.id) => all(),
                item => item.cloned().into_iter().collect(),
            },
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::tests::render;

    #[test]
    fn the_right_things_are_lifted() {
        let mut panel = ShelfPanel::example(7, false);
        let ids = |items: Vec<Item>| items.iter().map(|i| i.id).collect::<Vec<_>>();
        // Yang belum dipilih diseret sendiri, yang sudah dipilih membawa teman-temannya.
        assert_eq!(ids(panel.lifts(TILES)), [7]);
        panel.click(TILES + 4);
        assert_eq!(ids(panel.lifts(TILES + 2)), [6, 5]);
        assert_eq!(ids(panel.lifts(ALL)), [6, 5]);
        panel.click(TILES + 2);
        panel.click(TILES + 4);
        assert_eq!(panel.lifts(ALL).len(), 7);
        assert!(panel.lifts(TILES + 1).is_empty() && panel.lifts(COPY).is_empty() && panel.lifts(TILES + 90).is_empty());
    }

    #[test]
    fn every_button_stays_inside() {
        for (count, over) in [(0, false), (1, true), (7, false)] {
            let (hits, (w, h)) = render(&mut ShelfPanel::example(count, over), Some(TILES));
            assert!(hits.iter().all(|(a, _)| a.x >= 0.0 && a.x + a.w <= w && a.y + a.h <= h), "{count}");
            assert_eq!(hits.iter().any(|h| h.1 == ALL), count > 0);
        }
    }
}
