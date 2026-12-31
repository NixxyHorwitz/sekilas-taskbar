//! Laci: satu tombol di taskbar yang menyimpan modul-modul lain.
//!
//! Tampilannya disusun dari isi laci, jadi dibuat di [`view`] yang menerima semua modul.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Style, glyph};
use crate::config::Config;
use crate::popup::Panel;
use crate::popup::drawer::DrawerPanel;

/// Isinya id laci ini.
pub struct Drawer(pub &'static str);

const HOVER: u32 = 0;

const STYLES: &[Style] =
    &[("folder", "Folder"), ("deret", "Deretan ikon"), ("lencana", "Satu tombol"), ("kartu", "Kartu"), ("teks", "Teks saja")];

pub fn name(id: &str) -> &'static str {
    match id {
        "drawer2" => "Laci 2",
        "drawer3" => "Laci 3",
        _ => "Laci",
    }
}

/// Indeks modul di dalam laci, sesuai urutan pilihan pengguna.
pub fn contents(modules: &[Box<dyn Module>], cfg: &Config, id: &str) -> Vec<usize> {
    let items = cfg.group(id).items.iter().filter(|id| cfg.shows(id));
    items.filter_map(|id| modules.iter().position(|m| m.id() == id)).collect()
}

pub fn view(modules: &[Box<dyn Module>], cfg: &Config, id: &str, detail: Detail) -> Vec<Element> {
    let inside = contents(modules, cfg, id);
    let style = STYLES.iter().find(|s| s.0 == cfg.style(id)).map_or("folder", |s| s.0);
    // Yang sedang berjalan di dalam laci tetap terlihat dari luar.
    let title = inside.iter().find_map(|&i| modules[i].headline(cfg)).unwrap_or(name(id).into());
    let count = if inside.is_empty() { "Masih kosong".into() } else { format!("{} modul", inside.len()) };
    let folder = || Element::Folder { glyphs: inside.iter().map(|&i| glyph(modules[i].id())).collect(), action: 0 };
    let badge = || Element::Mark { mark: Mark::Badge { glyph: '\u{E8B7}', color: None }, action: 0 };
    let text = || Element::Text { title: title.clone(), subtitle: count.clone(), max_width: 120, action: 0 };
    let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: 0 };
    let icons = |most: usize| inside.iter().take(most).map(|&i| Element::Icon { glyph: glyph(modules[i].id()), action: 0 });
    let up = Element::Icon { glyph: '\u{E70E}', action: 0 };
    match (style, detail) {
        ("deret", Detail::Full) if !inside.is_empty() => icons(6).collect(),
        ("deret", Detail::Compact) if !inside.is_empty() => icons(2).collect(),
        ("deret", Detail::Mini) => vec![up],
        ("lencana", Detail::Full) => vec![badge(), text()],
        ("lencana", Detail::Compact) => vec![badge(), info(&inside.len().to_string(), "")],
        ("lencana", Detail::Mini) => vec![badge()],
        ("kartu", Detail::Full) => vec![Element::Back { tint: None }, folder(), text()],
        ("kartu", Detail::Compact) => vec![Element::Back { tint: None }, folder()],
        ("kartu", Detail::Mini) => vec![Element::Back { tint: None }, up],
        ("teks", Detail::Full) => vec![text()],
        ("teks", Detail::Compact) => vec![info(name(id), &format!("{} modul", inside.len()))],
        ("teks", Detail::Mini) => vec![info(&inside.len().to_string(), "modul")],
        (_, Detail::Full) => vec![folder(), text()],
        (_, Detail::Compact) => vec![folder()],
        (_, Detail::Mini) => vec![up],
    }
}

impl Module for Drawer {
    fn id(&self) -> &'static str {
        self.0
    }

    fn name(&self) -> &'static str {
        name(self.0)
    }

    fn view(&self, _cfg: &Config, _detail: Detail) -> Vec<Element> {
        Vec::new()
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(DrawerPanel::new(self.0)))
    }

    fn popup_on_hover(&self, _action: u32, cfg: &Config) -> bool {
        cfg.group(self.0).open_on_hover
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![MenuEntry::new("", "Buka saat mouse diarahkan", HOVER, cfg.group(self.0).open_on_hover)]
    }

    fn menu_click(&mut self, _id: u32, cfg: &mut Config) {
        let drawer = cfg.group_mut(self.0);
        drawer.open_on_hover = !drawer.open_on_hover;
    }
}
