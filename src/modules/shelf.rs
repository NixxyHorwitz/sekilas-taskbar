//! Tombol rak file di taskbar. Isinya ada di `shelf`.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose, glyph};
use crate::config::Config;
use crate::platform;
use crate::popup::Panel;
use crate::popup::shelf::ShelfPanel;
use crate::shelf::{Job, Kind, Shelf};

pub const ID: &str = "shelf";
const ORANGE: u32 = 0xE07B1A;

const CLEAR: u32 = 1;
const STAY_OPEN: u32 = 2;
const REMOVE_AFTER: u32 = 3;

const STYLES: &[Style] = &[TEXT_STYLES[0], TEXT_STYLES[1], TEXT_STYLES[2], ("besar", "Jumlah besar")];

#[derive(Default)]
pub struct ShelfModule {
    shelf: Shelf,
}

fn show(style: &str, detail: Detail, count: usize, newest: Option<&str>, over: bool) -> Vec<Element> {
    let glyph = glyph(ID);
    let number = count.to_string();
    let caption = match (over, count) {
        (true, _) => "Taruh di rak".into(),
        (_, 0) => "Seret ke sini".into(),
        _ => format!("{count} di rak"),
    };
    let value = if over { "Lepas di sini" } else { newest.unwrap_or("Rak file") };
    let button = Element::Icon { glyph, action: 0 };
    let counted = Element::Info { glyph: Some(glyph), top: number.clone(), bottom: String::new(), widest: "00", action: 0 };
    match (style, detail) {
        ("lencana", Detail::Compact | Detail::Mini) => vec![Element::Mark { mark: Mark::Badge { glyph, color: Some(ORANGE) }, action: 0 }],
        ("kartu", Detail::Compact) if count > 0 => vec![Element::Back { tint: None }, counted],
        ("kartu", Detail::Compact | Detail::Mini) => vec![Element::Back { tint: None }, button],
        ("besar", Detail::Mini) => vec![button],
        ("ikon", Detail::Compact) if count > 0 => vec![counted],
        ("ikon", Detail::Compact | Detail::Mini) => vec![button],
        ("besar", _) => compose(style, detail, Reading { glyph, color: None, value: &number, short: &number, widest: "00", caption: "Rak file", action: 0 }),
        _ => compose(style, detail, Reading { glyph, color: Some(ORANGE), value, short: value, widest: "", caption: &caption, action: 0 }),
    }
}

impl Module for ShelfModule {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Rak file"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let rack = self.shelf.rack.lock().unwrap();
        let newest = rack.items.first().map(|item| match item.kind {
            Kind::Text => "Teks",
            _ => item.name.as_str(),
        });
        show(self.style(cfg), detail, rack.items.len(), newest, rack.over)
    }

    fn resting(&self, _cfg: &Config) -> bool {
        let rack = self.shelf.rack.lock().unwrap();
        !rack.over
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if cfg.runs(ID) && !platform::is_settings() && !cfg!(test) {
            self.shelf.open();
        }
        None
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn rank(&self, _cfg: &Config) -> u8 {
        let rack = self.shelf.rack.lock().unwrap();
        match (rack.over, rack.items.is_empty()) {
            (true, _) => 100,
            (_, false) => 11,
            _ => 0,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn shelf(&self) -> Option<&Shelf> {
        Some(&self.shelf)
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(ShelfPanel::new(self.shelf.clone(), cfg.shelf.stay_open)))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let mut menu = vec![
            MenuEntry::new("", "Tetap terbuka saat pindah aplikasi", STAY_OPEN, cfg.shelf.stay_open),
            MenuEntry::new("", "Hapus dari rak setelah dilempar", REMOVE_AFTER, cfg.shelf.remove_after),
        ];
        if !self.shelf.rack.lock().unwrap().items.is_empty() {
            menu.push(MenuEntry::action("", '\u{E74D}', "Kosongkan rak", CLEAR));
        }
        menu
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            CLEAR => {
                let all = self.shelf.rack.lock().unwrap().items.iter().map(|i| i.id).collect();
                self.shelf.send(Job::Remove(all));
            }
            STAY_OPEN => cfg.shelf.stay_open = !cfg.shelf.stay_open,
            _ => cfg.shelf.remove_after = !cfg.shelf.remove_after,
        }
    }
}
