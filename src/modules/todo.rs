//! To-do dan catatan. Isinya dibuka sebagai pop-up di atas taskbar.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Style};
use crate::config::Config;
use crate::platform;
use crate::popup::Panel;
use crate::popup::todo::TodoPanel;
use crate::store::{Notebook, Task, now};
use crate::when;
use std::time::SystemTime;

const SHOW_NEXT: u32 = 0;
const HOVER: u32 = 1;

const OPEN: u32 = 0;
/// Menyelesaikan tugas yang sedang ditampilkan.
const FINISH: u32 = 1;
const GLYPH: char = '\u{E9D5}';

const STYLES: &[Style] = &[
    ("fokus", "Tugas berikutnya"),
    ("cincin", "Cincin"),
    ("kertas", "Kertas tempel"),
    ("titik", "Titik"),
    ("daftar", "Dua tugas"),
    ("angka", "Angka besar"),
];

/// Pengingat yang telat lebih dari ini, dalam menit, disebut terlewat.
const LATE: i64 = 5;

/// Isi notifikasi untuk semua tugas yang waktunya tiba bersamaan.
fn reminder(tasks: &[Task], now: i64) -> Option<Notice> {
    let (title, body) = match tasks {
        [] => return None,
        [task] => {
            let due = task.due().unwrap_or(now);
            let body = if now - due > LATE { format!("Terlewat: {}", when::label(due, now)) } else { "Sudah waktunya. Klik untuk membuka daftar.".into() };
            (task.text.clone(), body)
        }
        many => {
            let names: Vec<_> = many.iter().map(|t| t.text.as_str()).collect();
            (format!("{} tugas sudah waktunya", many.len()), names.join("\n"))
        }
    };
    Some(Notice { title, body, silent: false })
}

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
        let (all, open) = (self.book.tasks.len(), self.book.open_tasks());
        let done = all - open;
        let now = now();
        let first = self.book.next(now);
        let next = first.map(|i| &self.book.tasks[i]).filter(|_| cfg.todo.show_next);
        let count = if open > 0 { format!("{open} tugas") } else { "To-do".into() };
        let title = next.map_or(count.clone(), |t| t.text.trim().to_string());
        let progress = match (all, open) {
            (0, _) => "Tambah tugas".into(),
            (_, 0) => "Semua beres".into(),
            _ => next.and_then(|t| t.due_label(now)).unwrap_or_else(|| format!("{done} dari {all} selesai")),
        };
        let share = if all > 0 { done as f32 / all as f32 } else { 0.0 };

        let info = |top: &str, bottom: &str| Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action: OPEN };
        let text = |title: &str, subtitle: &str, max_width| Element::Text { title: title.into(), subtitle: subtitle.into(), max_width, action: OPEN };
        // Cincin yang penuh dan bercentang berarti tidak ada lagi yang perlu dikerjakan.
        let ring = || {
            let (text, glyph) = match (all, open) {
                (0, _) => (String::new(), Some('\u{E710}')),
                (_, 0) => (String::new(), Some('\u{E73E}')),
                _ => (open.to_string(), None),
            };
            Element::Mark { mark: Mark::Ring { level: share, text, glyph, color: None }, action: OPEN }
        };
        let note = || {
            let text = if all == 0 { "+".into() } else if open == 0 { "✓".into() } else { open.to_string() };
            Element::Mark { mark: Mark::Note(text), action: OPEN }
        };
        let dots = || Element::Mark { mark: Mark::Dots { done, total: all }, action: OPEN };
        let left = if open > 0 { "tersisa" } else { "beres" };
        match (self.style(cfg), detail) {
            ("fokus", Detail::Full) if next.is_some() => {
                vec![Element::Mark { mark: Mark::Check, action: FINISH }, text(&title, &progress, 170)]
            }
            ("fokus" | "cincin", Detail::Full) => vec![ring(), text(&title, &progress, 170)],
            ("cincin", Detail::Compact) => vec![ring(), info(&format!("{done}/{all}"), "")],
            ("kertas", Detail::Full) => vec![note(), text(&title, &progress, 170)],
            ("kertas", Detail::Compact) => vec![note(), info(if open > 0 { "tugas" } else { "Beres" }, "")],
            ("kertas", Detail::Mini) => vec![note()],
            ("titik", Detail::Full) => vec![dots(), text(&title, &progress, 150)],
            ("titik", Detail::Compact) => vec![dots(), info(&format!("{done}/{all}"), "")],
            ("titik", Detail::Mini) => vec![dots()],
            ("daftar", Detail::Full) => {
                let mut others = self.book.tasks.iter().enumerate().filter(|(i, t)| !t.done && Some(*i) != first);
                let second = others.next().map(|(_, t)| t).filter(|_| next.is_some());
                vec![Element::Icon { glyph: GLYPH, action: OPEN }, text(&title, second.map_or(&progress, |t| &t.text), 190)]
            }
            ("daftar", Detail::Compact) => vec![text(&title, &progress, 90)],
            ("daftar", Detail::Mini) => vec![Element::Icon { glyph: GLYPH, action: OPEN }],
            ("angka", Detail::Full) => {
                vec![Element::Big { text: open.to_string(), widest: "", action: OPEN }, text("tugas", if open > 0 { &progress } else { left }, 120)]
            }
            ("angka", Detail::Compact) => vec![Element::Big { text: open.to_string(), widest: "", action: OPEN }, info("tugas", "")],
            ("angka", Detail::Mini) => vec![info(&open.to_string(), "tugas")],
            (_, Detail::Mini) => vec![ring()],
            _ => vec![ring(), info(&count, if all > 0 { left } else { "" })],
        }
    }

    fn rank(&self, _cfg: &Config) -> u8 {
        let now = now();
        let open = self.book.tasks.iter().filter(|t| !t.done);
        // Yang lewat lebih dari sehari sudah bukan urusan mendadak.
        let nearest = open.clone().filter_map(Task::due).filter(|due| now - due < 1440).min();
        match nearest {
            Some(due) if due <= now => 72,
            Some(due) if due - now <= 60 => 66,
            Some(due) if due.div_euclid(1440) == now.div_euclid(1440) => 18,
            _ => if open.count() > 0 { 14 } else { 0 },
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn resting(&self, _cfg: &Config) -> bool {
        self.book.open_tasks() == 0
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        let stamp = Notebook::modified();
        if stamp != self.stamp {
            self.stamp = stamp;
            if let Ok(book) = Notebook::load() {
                self.book = book;
            }
        }
        let now = now();
        // Jendela pengaturan hanya menampilkan pratinjau; yang mengingatkan adalah widget.
        if platform::is_settings() || !cfg.runs(self.id()) || self.book.next_reminder().is_none_or(|due| due > now) {
            return None;
        }
        // Dibaca ulang supaya perubahan dari jendela lain tidak tertimpa.
        #[cfg(not(test))]
        {
            self.book = Notebook::load().ok()?;
        }
        let due = self.book.ring(now);
        #[cfg(not(test))]
        {
            self.book.save();
            self.stamp = Notebook::modified();
        }
        reminder(&due, now)
    }

    fn click(&mut self, action: u32, _cfg: &Config) -> Clicked {
        if action != FINISH {
            return Clicked::OpenPopup;
        }
        // Dibaca ulang supaya perubahan dari jendela lain tidak tertimpa.
        #[cfg(not(test))]
        {
            let Ok(book) = Notebook::load() else { return Clicked::OpenPopup };
            let shown = |book: &Notebook| book.next(now()).map(|i| book.tasks[i].clone());
            let same = shown(&book) == shown(&self.book);
            self.book = book;
            // Isinya baru saja berubah, jadi yang diklik bukan lagi tugas yang tampil.
            if !same {
                return Clicked::Done;
            }
        }
        if let Some(shown) = self.book.next(now()) {
            self.book.toggle_task(shown, now());
            #[cfg(not(test))]
            {
                self.book.save();
                self.stamp = Notebook::modified();
            }
        }
        Clicked::Done
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(TodoPanel::open()))
    }

    fn popup_on_hover(&self, action: u32, cfg: &Config) -> bool {
        cfg.todo.open_on_hover && action != FINISH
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_name_the_task_and_say_when_late() {
        let now = when::parse_stamp("2027-01-02 09:00").unwrap();
        let task = |text: &str, due: &str| Task { text: text.into(), due: due.into(), ..Task::default() };
        let text = |tasks: &[Task]| reminder(tasks, now).map(|n| (n.title, n.body));
        assert_eq!(text(&[]), None);
        assert!(text(&[task("rapat", "2027-01-02 09:00")]).unwrap().1.starts_with("Sudah waktunya"));
        assert_eq!(text(&[task("rapat", "2027-01-01 09:00")]), Some(("rapat".into(), "Terlewat: Kemarin 09:00".into())));
        let two = [task("a", "2027-01-02 09:00"), task("b", "2027-01-02 09:00")];
        assert_eq!(text(&two), Some(("2 tugas sudah waktunya".into(), "a\nb".into())));
    }

    #[test]
    fn the_circle_finishes_the_task_on_show() {
        let cfg = Config::default();
        let mut todo = Todo::default();
        todo.book.add_task("satu");
        todo.book.add_task("dua");
        let shown = |todo: &Todo| match &todo.view(&cfg, Detail::Full)[1] {
            Element::Text { title, subtitle, .. } => (title.clone(), subtitle.clone()),
            other => panic!("{other:?}"),
        };
        assert_eq!(todo.view(&cfg, Detail::Full)[0].action(), FINISH);
        todo.click(FINISH, &cfg);
        assert_eq!(shown(&todo), ("dua".into(), "1 dari 2 selesai".into()));
        todo.click(FINISH, &cfg);
        assert_eq!(shown(&todo), ("To-do".into(), "Semua beres".into()));
        // Tidak ada lagi yang bisa diselesaikan, jadi kliknya membuka daftar.
        assert_eq!(todo.view(&cfg, Detail::Full)[0].action(), OPEN);
    }
}
