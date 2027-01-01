//! Menu klik kanan. Semua pilihannya langsung terlihat, jadi tidak ada submenu yang harus
//! dibuka satu per satu, dan taskbar berubah saat itu juga.

use super::drawer::flow;
use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::{Config, DRAWERS, Mode, SYSTEM, ZOOM, accepts, is_drawer};
use crate::modules::{EntryKind, MenuEntry, Module, glyph};
use crate::render::{BRAND, Face, Theme};
use crate::{install, platform, update};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 304.0;
/// Menu utama lebih lebar, karena memuat semua modul.
const MAIN_WIDTH: f32 = 440.0;
const COLUMNS: usize = 3;
const PAD: f32 = 12.0;
const HEADER: f32 = 48.0;
const ROW: f32 = 34.0;
/// Baris judul di atas pilihan yang tidak muat di sebelah judulnya.
const LABEL: f32 = 26.0;
const CHIP: f32 = 27.0;
const GAP: f32 = 4.0;
const BUTTON: f32 = 34.0;
const LINE: f32 = 11.0;
/// Pilihan yang lebih banyak dari ini mendapat halaman sendiri.
const MOST_CHOICES: usize = 9;
const MERGE: &str = "Gabungkan dengan";

/// Pilihan tingkat tampilan dan namanya.
pub const MODES: [(Mode, &str); 4] =
    [(Mode::Auto, "Otomatis"), (Mode::Full, "Lengkap"), (Mode::Compact, "Ringkas"), (Mode::Mini, "Mini")];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    /// Entri menu milik modul dengan indeks ini.
    Module(usize, u32),
    Toggle(&'static str),
    Mode(&'static str, Mode),
    Zoom(&'static str, u32),
    /// Pilih gaya untuk modul dengan indeks ini.
    Style(usize, &'static str),
    /// Gabungkan modul pertama dengan yang kedua.
    Merge(&'static str, &'static str),
    /// Keluarkan dari laci atau gabungannya.
    Split(&'static str),
    /// Kembalikan semua isinya ke taskbar.
    Dissolve(&'static str),
    AutoFit,
    ResetPositions,
    Autostart,
    Install,
    Settings(&'static str),
    /// Tampilkan tawaran versi baru.
    ShowUpdate,
    Update,
    SkipUpdate,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Run(Command),
    /// Jalankan, lalu tutup menunya.
    Finish(Command),
    Open(&'static str),
    Back,
}

#[derive(Clone, Debug, PartialEq)]
struct Chip {
    label: String,
    glyph: Option<char>,
    on: bool,
    act: Act,
}

#[derive(Debug, PartialEq)]
enum Item {
    /// Pilih salah satu.
    Choice(&'static str, Vec<Chip>),
    /// Pilih salah satu warna. `None` berarti otomatis.
    Colors(&'static str, Vec<(Option<u32>, bool, Act)>),
    /// Daftar dua kolom yang masing-masing bisa dinyalakan.
    Grid(&'static str, Vec<Chip>),
    Buttons(Vec<Chip>),
    Stepper { label: &'static str, value: String, reset: Act, less: Option<Act>, more: Option<Act> },
    Switch(String, bool, Act),
    Link { glyph: char, label: String, value: String, act: Act },
    Line,
}

pub struct MenuPanel {
    /// Modul yang diatur, atau menu umum.
    module: Option<usize>,
    /// Kelompok pilihan yang sedang dibuka di halamannya sendiri.
    page: Option<&'static str>,
    title: &'static str,
    glyph: char,
    items: Vec<Item>,
    /// Arti tiap nomor aksi di gambar terakhir.
    acts: Vec<Act>,
}

fn module_items(entries: Vec<MenuEntry>, index: usize, page: Option<&str>) -> Vec<Item> {
    let act = |e: &MenuEntry| Act::Run(Command::Module(index, e.id));
    let chip = |e: &MenuEntry| {
        let glyph = if let EntryKind::Action(glyph) = e.kind { Some(glyph) } else { None };
        Chip { label: e.label.clone(), glyph, on: e.checked, act: act(e) }
    };
    let link = |e: &MenuEntry, glyph| Item::Link { glyph, label: e.label.clone(), value: String::new(), act: act(e) };
    let mut items = Vec::new();
    for group in entries.chunk_by(|a, b| a.group == b.group && (a.kind.is_action() == b.kind.is_action())) {
        let name = group[0].group;
        if page.is_some_and(|page| page != name) {
            continue;
        }
        match (name, group[0].kind) {
            // Tindakan milik kelompok yang punya halaman sendiri cukup tampil di sana.
            (name, EntryKind::Action(_)) if !name.is_empty() && page.is_none() => {}
            ("", EntryKind::Action(_)) if group.len() > 1 => items.push(Item::Buttons(group.iter().map(chip).collect())),
            (_, EntryKind::Action(glyph)) => items.extend(group.iter().map(|e| link(e, glyph))),
            ("", _) => items.extend(group.iter().map(|e| Item::Switch(e.label.clone(), e.checked, act(e)))),
            (name, EntryKind::Color(_)) => {
                let color = |e: &MenuEntry| if let EntryKind::Color(color) = e.kind { color } else { None };
                items.push(Item::Colors(name, group.iter().map(|e| (color(e), e.checked, act(e))).collect()));
            }
            // Nama panjang memakan satu baris sendiri-sendiri, misalnya nama kartu grafis.
            (name, _) if page.is_none() && (group.len() > MOST_CHOICES || group.len() > 2 && group.iter().any(|e| e.label.chars().count() > 22)) => {
                let value = group.iter().find(|e| e.checked).map_or("Pilihan sendiri".into(), |e| e.label.clone());
                items.push(Item::Link { glyph: if name == "Kota" { '\u{E819}' } else { '\u{E8FD}' }, label: name.into(), value, act: Act::Open(name) });
            }
            // Di halamannya sendiri, judulnya sudah ada di atas.
            (name, _) => items.push(Item::Choice(if page.is_some() { "" } else { name }, group.iter().map(chip).collect())),
        }
    }
    items
}

impl MenuPanel {
    pub fn new(module: Option<usize>) -> Self {
        Self { module, page: None, title: "Sekilas", glyph: '\u{E9D9}', items: Vec::new(), acts: Vec::new() }
    }

    fn build(&self, modules: &[Box<dyn Module>], cfg: &Config) -> Vec<Item> {
        let button = |glyph, label: &str, command| Chip { label: label.into(), glyph: Some(glyph), on: false, act: Act::Finish(command) };
        let Some(index) = self.module else {
            // Laci tambahan baru ada gunanya setelah dibuat lewat penggabungan.
            let listed = modules.iter().filter(|m| !DRAWERS[1..].contains(&m.id()) || cfg.shows(m.id()));
            let shown = listed.map(|m| Chip {
                label: m.name().into(),
                glyph: Some(glyph(m.id())),
                on: cfg.shows(m.id()),
                act: Act::Run(Command::Toggle(m.id())),
            });
            let mut items = vec![
                Item::Grid("Modul yang tampil", shown.collect()),
                Item::Line,
                Item::Switch("Rapikan otomatis".into(), cfg.auto_fit, Act::Run(Command::AutoFit)),
                Item::Switch("Jalankan saat Windows menyala".into(), platform::autostart_enabled(), Act::Run(Command::Autostart)),
                Item::Link {
                    glyph: '\u{E777}',
                    label: "Kembalikan semua posisi".into(),
                    value: String::new(),
                    act: Act::Run(Command::ResetPositions),
                },
            ];
            if let Some(release) = update::stage().release() {
                let label = format!("Perbarui ke {}", release.version);
                let act = Act::Finish(Command::ShowUpdate);
                items.insert(0, Item::Link { glyph: '\u{E896}', label, value: String::new(), act });
                items.insert(1, Item::Line);
            }
            if !install::is_installed_copy() {
                let act = Act::Finish(Command::Install);
                items.push(Item::Link { glyph: '\u{E896}', label: "Pasang ke Windows".into(), value: String::new(), act });
            }
            let ends = [button('\u{E713}', "Pengaturan", Command::Settings("")), button('\u{E7E8}', "Keluar", Command::Quit)];
            items.extend([Item::Line, Item::Buttons(ends.into())]);
            return items;
        };

        let module = &modules[index];
        let id = module.id();
        if self.page == Some(MERGE) {
            let partner = |m: &&Box<dyn Module>| m.id() != id && (cfg.on_bar(m.id()) || cfg.container(id) != cfg.container(m.id()) && accepts(m.id(), id) && cfg.shows(m.id()));
            let row = |m: &Box<dyn Module>| Item::Link {
                glyph: glyph(m.id()),
                label: m.name().into(),
                value: String::new(),
                act: Act::Finish(Command::Merge(id, m.id())),
            };
            return modules.iter().filter(partner).map(row).collect();
        }
        let mut items = module_items(module.menu(cfg), index, self.page);
        if self.page.is_some() {
            return items;
        }
        let style = module.style(cfg);
        let chips = module.styles().iter().map(|&(key, name)| Chip {
            label: name.into(),
            glyph: None,
            on: key == style,
            act: Act::Run(Command::Style(index, key)),
        });
        // Tombol tindakan tetap paling atas, lalu gaya, lalu pilihan lainnya.
        let at = usize::from(matches!(items.first(), Some(Item::Buttons(_))));
        items.insert(at, Item::Choice("Gaya", chips.collect()));
        if !items.is_empty() {
            items.push(Item::Line);
        }
        let display = cfg.display(id);
        let mode = |(mode, name): (Mode, &str)| Chip {
            label: name.into(),
            glyph: None,
            on: display.mode == mode,
            act: Act::Run(Command::Mode(id, mode)),
        };
        items.push(Item::Choice("Tampilan", MODES.map(mode).into()));
        let zoom = |to: u32| (ZOOM.contains(&to) && to != display.zoom).then_some(Act::Run(Command::Zoom(id, to)));
        items.push(Item::Stepper {
            label: "Ukuran",
            value: format!("{}%", display.zoom),
            reset: Act::Run(Command::Zoom(id, 100)),
            less: zoom((display.zoom - 5).max(*ZOOM.start())),
            more: zoom((display.zoom + 5).min(*ZOOM.end())),
        });
        let link = |glyph, label: &str, act| Item::Link { glyph, label: label.into(), value: String::new(), act };
        match cfg.container(id) {
            Some(SYSTEM) => items.push(link('\u{E8A7}', "Keluarkan dari gabungan", Act::Finish(Command::Split(id)))),
            Some(_) => items.push(link('\u{E8A7}', "Keluarkan dari laci", Act::Finish(Command::Split(id)))),
            None if modules.iter().any(|m| m.id() != id && cfg.on_bar(m.id())) => items.push(link('\u{E71B}', MERGE, Act::Open(MERGE))),
            None => {}
        }
        if (is_drawer(id) || id == SYSTEM) && !cfg.group(id).items.is_empty() {
            let label = if id == SYSTEM { "Pisahkan semua" } else { "Bongkar laci" };
            items.push(link('\u{E7A7}', label, Act::Finish(Command::Dissolve(id))));
        }
        let ends = [button('\u{E713}', "Setelan lengkap", Command::Settings(id)), button('\u{ED1A}', "Sembunyikan", Command::Toggle(id))];
        items.extend([Item::Line, Item::Buttons(ends.into())]);
        items
    }

    /// Mencatat arti satu bagian yang bisa diklik, dan mengembalikan apakah mouse di atasnya.
    fn hit(&mut self, p: &mut Painter, a: Area, act: &Act) -> bool {
        self.acts.push(act.clone());
        p.hit(a, self.acts.len() as u32 - 1)
    }

    fn paint_chip(&mut self, p: &mut Painter, a: Area, chip: &Chip) {
        let theme = p.theme;
        let hover = self.hit(p, a, &chip.act);
        let (back, ink) = match (chip.on, hover) {
            (true, _) => (BRAND, 0xFFFFFFFF),
            (false, true) => (theme.ink(0x20), theme.ink(0xFF)),
            (false, false) => (theme.ink(0x10), theme.ink(0xD0)),
        };
        p.canvas.fill(a, p.px(6.0), back);
        let inside = Area { x: a.x + p.px(5.0), w: a.w - p.px(10.0), ..a };
        p.text((Face::Text, 12.0), &chip.label, inside, ink, DT_CENTER);
    }

    fn paint_button(&mut self, p: &mut Painter, a: Area, chip: &Chip) {
        let theme = p.theme;
        let hover = self.hit(p, a, &chip.act);
        p.canvas.fill(a, p.px(7.0), theme.ink(if hover { 0x20 } else { 0x10 }));
        let ink = theme.ink(if hover { 0xFF } else { 0xDC });
        let room = a.w - p.px(12.0);
        let width = (theme.measure(Face::Text, 12.0, &chip.label) + p.px(2.0)).min(room - p.px(20.0));
        let x = a.x + (a.w - width - p.px(20.0)) / 2.0;
        p.icon(chip.glyph.unwrap_or(' '), 13.0, Area { x, w: p.px(14.0), ..a }, ink);
        p.text((Face::Text, 12.0), &chip.label, Area { x: x + p.px(20.0), w: width, ..a }, ink, DT_LEFT);
    }

    /// Latar baris yang menyala saat ditunjuk, sedikit lebih lebar dari isinya.
    fn paint_row(&mut self, p: &mut Painter, a: Area, act: &Act) {
        let wide = Area { x: a.x - p.px(6.0), w: a.w + p.px(12.0), y: a.y + p.px(1.0), h: a.h - p.px(2.0) };
        if self.hit(p, wide, act) {
            p.canvas.fill(wide, p.px(6.0), p.theme.ink(0x12));
        }
    }

    fn paint_item(&mut self, p: &mut Painter, a: Area, item: &Item) {
        let theme = p.theme;
        let (font, ink) = ((Face::Text, 12.5), theme.ink(0xEC));
        match item {
            Item::Choice(label, chips) => {
                let (inline, places) = chip_places(theme, label, chips);
                let title = Area { h: p.px(if inline { ROW } else { label_height(label) }), ..a };
                p.text(font, label, title, ink, DT_LEFT);
                let top = if inline { a.y + p.px((ROW - CHIP) / 2.0) } else { a.y + title.h };
                for (chip, (row, x, w)) in chips.iter().zip(places) {
                    let y = top + p.px((CHIP + GAP) * row as f32);
                    self.paint_chip(p, Area::new(a.x + x, y, w, p.px(CHIP)), chip);
                }
            }
            Item::Colors(label, colors) => {
                p.text(font, label, a, ink, DT_LEFT);
                let step = p.px(23.0);
                for ((color, on, act), k) in colors.iter().rev().zip(0..) {
                    let (cx, cy) = (a.x + a.w - step * (k as f32 + 0.5) + p.px(3.0), a.y + a.h / 2.0);
                    let hover = self.hit(p, Area::circle(cx, cy, step / 2.0), act);
                    let radius = p.px(if hover || *on { 8.5 } else { 7.5 });
                    if *on {
                        p.canvas.ring((cx, cy), p.px(11.0), p.px(1.5), 1.0, theme.ink(0xFF));
                    }
                    let dot = Area::circle(cx, cy, radius);
                    match color {
                        Some(color) => {
                            // Garis tipis supaya putih tetap terlihat di latar terang.
                            p.canvas.fill(dot, radius, theme.ink(0x30));
                            let inner = radius - p.px(0.75);
                            p.canvas.fill(Area::circle(cx, cy, inner), inner, 0xFF000000 | color);
                        }
                        None => {
                            p.canvas.fill(dot, radius, theme.ink(0x30));
                            p.text((Face::Strong, 10.0), "A", dot, theme.ink(0xFF), DT_CENTER);
                        }
                    }
                }
            }
            Item::Grid(label, chips) => {
                p.text(font, label, Area { h: p.px(LABEL), ..a }, ink, DT_LEFT);
                let width = (a.w - p.px(GAP * (COLUMNS - 1) as f32)) / COLUMNS as f32;
                for (chip, k) in chips.iter().zip(0..) {
                    let (row, column) = ((k / COLUMNS) as f32, (k % COLUMNS) as f32);
                    let cell = Area::new(
                        a.x + (width + p.px(GAP)) * column,
                        a.y + p.px(LABEL + (CHIP + GAP) * row),
                        width,
                        p.px(CHIP),
                    );
                    let hover = self.hit(p, cell, &chip.act);
                    p.canvas.fill(cell, p.px(6.0), theme.ink(if hover { 0x20 } else if chip.on { 0x14 } else { 0x06 }));
                    let (mark, text) = if chip.on { (p.accent(), theme.ink(0xF0)) } else { (theme.ink(0x60), theme.ink(0x80)) };
                    p.icon(chip.glyph.unwrap_or(' '), 13.0, Area { x: cell.x + p.px(6.0), w: p.px(18.0), ..cell }, mark);
                    let name = Area { x: cell.x + p.px(29.0), w: cell.w - p.px(32.0), ..cell };
                    p.text((Face::Text, 12.0), &chip.label, name, text, DT_LEFT);
                }
            }
            Item::Buttons(chips) => {
                let width = (a.w - p.px(GAP) * (chips.len() - 1) as f32) / chips.len() as f32;
                for (chip, k) in chips.iter().zip(0..) {
                    let x = a.x + (width + p.px(GAP)) * k as f32;
                    self.paint_button(p, Area { x, w: width, h: p.px(BUTTON - GAP), ..a }, chip);
                }
            }
            Item::Stepper { label, value, reset, less, more } => {
                p.text(font, label, a, ink, DT_LEFT);
                let size = p.px(CHIP);
                let y = a.y + (a.h - size) / 2.0;
                let right = a.x + a.w - size;
                for (x, glyph, act) in [(right, '\u{E710}', more), (right - p.px(52.0) - size, '\u{E738}', less)] {
                    let cell = Area::new(x, y, size, size);
                    let hover = act.as_ref().is_some_and(|act| self.hit(p, cell, act));
                    p.canvas.fill(cell, p.px(6.0), theme.ink(if hover { 0x20 } else { 0x10 }));
                    p.icon(glyph, 10.0, cell, theme.ink(if act.is_some() { 0xE0 } else { 0x40 }));
                }
                let middle = Area::new(right - p.px(52.0), y, p.px(52.0), size);
                let hover = self.hit(p, middle, reset);
                p.text((Face::Strong, 12.5), value, middle, if hover { p.accent() } else { theme.ink(0xF0) }, DT_CENTER);
            }
            Item::Switch(label, on, act) => {
                self.paint_row(p, a, act);
                p.text(font, label, Area { w: a.w - p.px(44.0), ..a }, ink, DT_LEFT);
                let track = Area::new(a.x + a.w - p.px(32.0), a.y + a.h / 2.0 - p.px(9.0), p.px(32.0), p.px(18.0));
                p.canvas.fill(track, p.px(9.0), if *on { BRAND } else { theme.ink(0x30) });
                let x = if *on { track.x + track.w - p.px(9.0) } else { track.x + p.px(9.0) };
                p.canvas.fill(Area::circle(x, track.y + p.px(9.0), p.px(6.0)), p.px(6.0), 0xFFFFFFFF);
            }
            Item::Link { glyph, label, value, act } => {
                self.paint_row(p, a, act);
                p.icon(*glyph, 13.0, Area { w: p.px(16.0), ..a }, theme.ink(0xB0));
                let chevron = Area { x: a.x + a.w - p.px(12.0), w: p.px(12.0), ..a };
                let inside = Area { x: a.x + p.px(24.0), w: a.w - p.px(24.0 + 18.0), ..a };
                p.text(font, label, inside, ink, DT_LEFT);
                if let Act::Open(_) = act {
                    p.text((Face::Text, 12.0), value, inside, theme.ink(0x98), DT_RIGHT);
                    p.icon('\u{E76C}', 9.0, chevron, theme.ink(0x98));
                }
            }
            Item::Line => {
                let y = (a.y + a.h / 2.0).floor();
                p.canvas.fill(Area::new(a.x, y, a.w, p.px(1.0).max(1.0)), 0.0, theme.ink(0x18));
            }
        }
    }
}

fn label_height(label: &str) -> f32 {
    if label.is_empty() { 0.0 } else { LABEL }
}

/// Letak pilihan, dan apakah semuanya muat di sebelah judulnya.
fn chip_places(theme: &Theme, label: &str, chips: &[Chip]) -> (bool, Vec<(usize, f32, f32)>) {
    let (room, gap) = (theme.px(WIDTH - 2.0 * PAD), theme.px(GAP));
    let widths: Vec<f32> =
        chips.iter().map(|c| (theme.measure(Face::Text, 12.0, &c.label) + theme.px(18.0)).ceil()).collect();
    let total = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
    if total + theme.measure(Face::Text, 12.5, label) + theme.px(12.0) > room {
        return (false, flow(&widths, room, gap));
    }
    let mut x = room - total;
    let places = widths.into_iter().map(|w| {
        x += w + gap;
        (0, x - w - gap, w)
    });
    (true, places.collect())
}

fn height(theme: &Theme, item: &Item) -> f32 {
    theme.px(match item {
        Item::Choice(label, chips) => match chip_places(theme, label, chips) {
            (true, _) => ROW,
            (false, places) => label_height(label) + (CHIP + GAP) * (places.last().map_or(0, |p| p.0) + 1) as f32 + 2.0,
        },
        Item::Grid(_, chips) => LABEL + (CHIP + GAP) * chips.len().div_ceil(COLUMNS) as f32,
        Item::Buttons(_) => BUTTON,
        Item::Line => LINE,
        _ => ROW,
    })
}

impl Panel for MenuPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let items: f32 = self.items.iter().map(|item| height(theme, item)).sum();
        (theme.px(if self.module.is_none() { MAIN_WIDTH } else { WIDTH }).round(), (theme.px(HEADER + PAD - GAP) + items).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        self.acts.clear();
        let theme = p.theme;
        let pad = p.px(PAD);
        let column = Area { x: frame.x + pad, w: frame.w - 2.0 * pad, ..frame };
        let size = p.px(26.0);
        let mark = Area::new(column.x, frame.y + p.px(11.0), size, size);
        let mut left = mark.x + size + p.px(10.0);
        if self.page.is_some() {
            if self.hit(p, mark, &Act::Back) {
                p.canvas.fill(mark, p.px(7.0), theme.ink(0x18));
            }
            p.icon('\u{E72B}', 13.0, mark, theme.ink(0xE0));
            left -= p.px(4.0);
        } else {
            p.brand(mark, p.px(7.0));
            p.icon(self.glyph, 14.0, mark, 0xFFFFFFFF);
        }
        let title = Area::new(left, mark.y, column.x + column.w - left, size);
        p.text((Face::Strong, 14.0), self.page.unwrap_or(self.title), title, theme.ink(0xFF), DT_LEFT);

        let mut y = frame.y + p.px(HEADER);
        let items = std::mem::take(&mut self.items);
        for item in &items {
            let h = height(theme, item);
            self.paint_item(p, Area { y, h, ..column }, item);
            y += h;
        }
        self.items = items;
    }

    fn click(&mut self, action: u32) -> Response {
        match self.acts.get(action as usize).cloned() {
            Some(Act::Run(command)) => Response::Run { command, close: false },
            Some(Act::Finish(command)) => Response::Run { command, close: true },
            Some(Act::Open(page)) => {
                self.page = Some(page);
                Response::Stay
            }
            Some(Act::Back) => {
                self.page = None;
                Response::Stay
            }
            None => Response::Stay,
        }
    }

    fn refresh(&mut self, modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        if let Some(index) = self.module {
            (self.title, self.glyph) = (modules[index].name(), glyph(modules[index].id()));
        }
        let items = self.build(modules, cfg);
        let changed = items != self.items;
        self.items = items;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules;
    use crate::popup::tests::{render, save};

    fn all_menus(cfg: &Config, mut check: impl FnMut(&str, &mut MenuPanel)) {
        let modules = modules::all(cfg);
        for index in (0..modules.len()).map(Some).chain([None]) {
            let mut menu = MenuPanel::new(index);
            menu.refresh(&modules, cfg);
            let name = menu.title;
            check(name, &mut menu);
        }
    }

    #[test]
    fn every_menu_fits_and_nothing_overlaps() {
        all_menus(&Config::default(), |name, menu| {
            let (hits, size) = render(menu, None);
            assert!(size.1 < 620.0, "{name}: tinggi {}", size.1);
            for (k, (a, _)) in hits.iter().enumerate() {
                assert!(a.x >= 0.0 && a.x + a.w <= size.0 && a.y + a.h <= size.1, "{name}: keluar batas");
                for (b, _) in &hits[k + 1..] {
                    let apart = a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5;
                    assert!(apart, "{name}: {a:?} menimpa {b:?}");
                }
            }
        });
    }

    #[test]
    fn long_lists_open_on_their_own_page() {
        let cfg = Config::default();
        let modules = modules::all(&cfg);
        let index = modules.iter().position(|m| m.id() == "weather").unwrap();
        let mut menu = MenuPanel::new(Some(index));
        menu.refresh(&modules, &cfg);
        render(&mut menu, None);
        let open = menu.acts.iter().position(|a| matches!(a, Act::Open(_))).unwrap();
        menu.click(open as u32);
        assert!(menu.refresh(&modules, &cfg));
        render(&mut menu, None);
        assert_eq!(menu.acts[0], Act::Back);
        // Semua kota, ditambah pencarian dan tombol kembali.
        let cities = modules[index].menu(&cfg).iter().filter(|e| e.group == "Kota").count();
        assert_eq!(menu.acts.len(), cities + 1);
        menu.click(0);
        menu.refresh(&modules, &cfg);
        assert!(matches!(menu.items.last(), Some(Item::Buttons(_))));
    }

    /// Menggambar semua menu ke folder sementara: `cargo test menu_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn menu_sheet() {
        for light in [false, true] {
            all_menus(&Config::default(), |name, menu| save(menu, light, name));
            let cfg = Config::default();
            let modules = modules::all(&cfg);
            let mut merge = MenuPanel::new(Some(1));
            merge.page = Some(MERGE);
            merge.module = modules.iter().position(|m| m.id() == "cpu");
            merge.refresh(&modules, &cfg);
            save(&mut merge, light, "Gabung");
            let release = update::Release::sample();
            let stages = [
                update::Stage::Available(release.clone()),
                update::Stage::Downloading(release.clone(), 62),
                update::Stage::Failed(Some(release), "Unduhan terputus".into()),
            ];
            for (n, stage) in stages.into_iter().enumerate() {
                save(&mut crate::popup::update::UpdatePanel { stage }, light, &format!("Pembaruan{n}"));
            }
        }
    }
}
