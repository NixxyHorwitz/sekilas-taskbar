//! To-do dan catatan. Isinya dibuka sebagai pop-up di atas taskbar.

use super::countdown::shorten;
use super::{Clicked, Detail, Element, MenuEntry, Module, Notice};
use crate::config::Config;
use crate::popup::Panel;
use crate::popup::todo::TodoPanel;
use crate::store::Notebook;
use std::time::SystemTime;

const SHOW_NEXT: u32 = 0;
const HOVER: u32 = 1;

#[derive(Default)]
pub struct Todo {
    book: Notebook,
    stamp: Option<SystemTime>,
}

impl Module for Todo {
    fn id(&self) -> &'static str {
        "todo"
    }

    fn name(&self) -> &'static str {
        "To-do & catatan"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let open = self.book.open_tasks();
        if detail == Detail::Mini {
            let badge = if open > 0 { open.to_string() } else { String::new() };
            return vec![Element::Icon { glyph: '\u{E9D5}', badge, action: 0 }];
        }
        if detail == Detail::Compact {
            let top = if open > 0 { open.to_string() } else { "To-do".into() };
            return vec![Element::Info { glyph: Some('\u{E9D5}'), top, bottom: String::new(), widest: "", action: 0 }];
        }
        let next = self.book.tasks.first().filter(|t| !t.done && cfg.todo.show_next);
        let top = next.map_or("To-do".into(), |t| shorten(&t.text, 20));
        let bottom = match open {
            0 if self.book.tasks.is_empty() => "Tambah tugas".into(),
            0 => "Semua beres".into(),
            n => format!("{n} tugas"),
        };
        vec![Element::Info { glyph: Some('\u{E9D5}'), top, bottom, widest: "", action: 0 }]
    }

    fn resting(&self, _cfg: &Config) -> bool {
        self.book.open_tasks() == 0
    }

    fn tick(&mut self, _cfg: &Config) -> Option<Notice> {
        let stamp = Notebook::modified();
        if stamp != self.stamp {
            self.stamp = stamp;
            if let Ok(book) = Notebook::load() {
                self.book = book;
            }
        }
        None
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(TodoPanel::open()))
    }

    fn popup_on_hover(&self, _action: u32, cfg: &Config) -> bool {
        cfg.todo.open_on_hover
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Tampilkan tugas berikutnya", SHOW_NEXT, cfg.todo.show_next),
            MenuEntry::new("", "Buka saat mouse diarahkan", HOVER, cfg.todo.open_on_hover),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            HOVER => cfg.todo.open_on_hover = !cfg.todo.open_on_hover,
            _ => cfg.todo.show_next = !cfg.todo.show_next,
        }
    }
}
