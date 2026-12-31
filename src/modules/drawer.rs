//! Laci: satu tombol di taskbar yang menyimpan modul-modul lain.
//!
//! Tampilannya disusun dari isi laci, jadi dibuat di [`view`] yang menerima semua modul.

use super::{Clicked, Detail, Element, MenuEntry, Module, glyph};
use crate::config::{Config, DRAWER};
use crate::popup::Panel;
use crate::popup::drawer::DrawerPanel;

pub struct Drawer;

/// Indeks modul di dalam laci, sesuai urutan pilihan pengguna.
pub fn contents(modules: &[Box<dyn Module>], cfg: &Config) -> Vec<usize> {
    let items = cfg.drawer.items.iter().filter(|id| cfg.shows(id));
    items.filter_map(|id| modules.iter().position(|m| m.id() == id)).collect()
}

pub fn view(modules: &[Box<dyn Module>], cfg: &Config, detail: Detail) -> Vec<Element> {
    let inside = contents(modules, cfg);
    if detail == Detail::Mini {
        return vec![Element::Icon { glyph: '\u{E70E}', badge: String::new(), action: 0 }];
    }
    let mut elements = vec![Element::Folder { glyphs: inside.iter().map(|&i| glyph(modules[i].id())).collect(), action: 0 }];
    if detail == Detail::Full {
        // Yang sedang berjalan di dalam laci tetap terlihat dari luar.
        let title = inside.iter().find_map(|&i| modules[i].headline(cfg));
        let subtitle = if inside.is_empty() { "Masih kosong".into() } else { format!("{} modul", inside.len()) };
        elements.push(Element::Text { title: title.unwrap_or("Laci".into()), subtitle, max_width: 120, action: 0 });
    }
    elements
}

impl Module for Drawer {
    fn id(&self) -> &'static str {
        DRAWER
    }

    fn name(&self) -> &'static str {
        "Laci"
    }

    fn view(&self, _cfg: &Config, _detail: Detail) -> Vec<Element> {
        Vec::new()
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(DrawerPanel::default()))
    }

    fn popup_on_hover(&self, _action: u32, cfg: &Config) -> bool {
        cfg.drawer.open_on_hover
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![MenuEntry::new("", "Buka saat mouse diarahkan", 0, cfg.drawer.open_on_hover)]
    }

    fn menu_click(&mut self, _id: u32, cfg: &mut Config) {
        cfg.drawer.open_on_hover = !cfg.drawer.open_on_hover;
    }
}
