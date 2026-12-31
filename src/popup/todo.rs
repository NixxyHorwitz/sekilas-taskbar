//! Daftar to-do dan catatan.

use super::input::Input;
use super::{Key, Painter, Panel, Response, ease};
use crate::canvas::Area;
use crate::platform;
use crate::render::{Face, Theme};
use crate::store::{Notebook, Task};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const TASKS: u32 = 1;
const NOTES: u32 = 2;
const SUBMIT: u32 = 3;
const CLEAR: u32 = 4;
const UNDO: u32 = 5;
const FIELD: u32 = 6;
/// Id di atas ini berarti `ROWS + baris * PER_ROW + tombol`.
const ROWS: u32 = 1000;
const PER_ROW: u32 = 4;
const OPEN: u32 = 0;
const EDIT: u32 = 1;
const REMOVE: u32 = 2;
const COPY: u32 = 3;

// Ukuran pada skala 100%.
const WIDTH: f32 = 280.0;
const PAD: f32 = 10.0;
const LIST_TOP: f32 = 77.0;
const FOOTER: f32 = 30.0;
/// Jarak bawah saat tidak ada baris kaki.
const BOTTOM: f32 = 8.0;
const EMPTY: f32 = 44.0;
const LIST_MAX: f32 = 300.0;
const TEXT_SIZE: f32 = 12.5;
/// Jarak atas dan bawah teks di dalam baris.
const ROW_PAD: f32 = 5.0;

const MOTION: Duration = Duration::from_millis(190);

/// Perpindahan dari susunan lama ke susunan baru.
struct Motion {
    start: Instant,
    /// Letak lama tiap baris, dengan nomor pengenal yang sama.
    rows: Vec<(u32, f32)>,
    list: f32,
}

enum Removed {
    Task(usize, Task),
    Note(usize, String),
}

pub struct TodoPanel {
    book: Notebook,
    notes: bool,
    input: Input,
    /// Baris yang sedang diedit di kotak ketik.
    editing: Option<usize>,
    removed: Option<Removed>,
    scroll: f32,
    /// Sejauh apa daftar bisa digulir, dihitung saat menggambar.
    overflow: f32,
    caret_on: bool,
    /// Pengenal tiap baris yang tetap walaupun urutannya berubah.
    ids: Vec<u32>,
    next_id: u32,
    /// Susunan yang terakhir digambar: letak tiap baris dan tinggi daftar.
    drawn: (Vec<(u32, f32)>, f32),
    motion: Option<Motion>,
    /// Baris yang baru dicentang atau dibuka lagi.
    ticked: Option<u32>,
}

impl TodoPanel {
    pub fn open() -> Self {
        Self::with(Notebook::load().unwrap_or_default())
    }

    fn with(book: Notebook) -> Self {
        Self {
            book,
            notes: false,
            input: Input::default(),
            editing: None,
            removed: None,
            scroll: 0.0,
            overflow: 0.0,
            caret_on: true,
            ids: Vec::new(),
            next_id: 0,
            drawn: (Vec::new(), 0.0),
            motion: None,
            ticked: None,
        }
        .numbered()
    }

    fn numbered(mut self) -> Self {
        self.renumber();
        self
    }

    /// Memberi pengenal baru untuk semua baris, misalnya setelah pindah tab.
    fn renumber(&mut self) {
        let count = self.rows().len() as u32;
        self.ids = (self.next_id..self.next_id + count).collect();
        self.next_id += count;
    }

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Mulai menggerakkan baris dari tempat yang sekarang terlihat.
    fn animate(&mut self) {
        let (rows, list) = self.drawn.clone();
        self.motion = Some(Motion { start: Instant::now(), rows, list });
    }

    /// Seberapa jauh gerakan berjalan; 1.0 berarti diam.
    fn progress(&self) -> f32 {
        self.motion.as_ref().map_or(1.0, |m| ease(m.start, MOTION))
    }

    fn has_footer(&self) -> bool {
        self.removed.is_some() || !self.notes && self.book.open_tasks() < self.book.tasks.len()
    }

    fn rows(&self) -> Vec<&str> {
        if self.notes {
            self.book.notes.iter().map(String::as_str).collect()
        } else {
            self.book.tasks.iter().map(|t| t.text.as_str()).collect()
        }
    }

    /// Kolom teks: kiri setelah kotak centang, kanan sebelum tombol edit dan hapus.
    fn text_width(&self, theme: &Theme) -> f32 {
        let (left, right) = if self.notes { (8.0, 8.0) } else { (28.0, 8.0) };
        theme.px(WIDTH - 2.0 * PAD - left - right)
    }

    fn heights(&self, theme: &Theme) -> Vec<f32> {
        let width = self.text_width(theme);
        let height = |text| theme.paragraph_height(Face::Text, TEXT_SIZE, text, width) + theme.px(2.0 * ROW_PAD + 2.0);
        self.rows().into_iter().map(|text| height(text).ceil()).collect()
    }

    fn list_height(&self, theme: &Theme) -> f32 {
        let rows = self.heights(theme).iter().sum::<f32>();
        let target = if rows == 0.0 { theme.px(EMPTY) } else { rows.min(theme.px(LIST_MAX)) };
        let from = self.motion.as_ref().map_or(target, |m| m.list);
        from + (target - from) * self.progress()
    }

    fn save(&self) {
        // Pengujian tidak boleh menyentuh file sungguhan.
        if !cfg!(test) {
            self.book.save();
        }
    }

    fn switch(&mut self, notes: bool) {
        if self.notes != notes {
            self.notes = notes;
            (self.editing, self.removed, self.scroll) = (None, None, 0.0);
            self.input.take();
            self.renumber();
            self.motion = None;
        }
    }

    fn submit(&mut self) {
        let text = self.input.take().trim().to_string();
        let editing = self.editing.take();
        if text.is_empty() {
            return;
        }
        self.removed = None;
        self.animate();
        let id = self.new_id();
        match (editing, self.notes) {
            (Some(row), true) if row < self.book.notes.len() => self.book.notes[row] = text,
            (Some(row), false) if row < self.book.tasks.len() => self.book.tasks[row].text = text,
            (_, true) => {
                self.book.notes.insert(0, text);
                self.ids.insert(0, id);
                self.scroll = 0.0;
            }
            (_, false) => {
                self.ids.insert(self.book.open_tasks(), id);
                self.book.add_task(&text);
                // Tugas baru ada di akhir kelompok yang belum selesai.
                self.scroll = if self.book.open_tasks() == self.book.tasks.len() { f32::MAX } else { self.scroll };
            }
        }
        self.save();
    }

    fn click_row(&mut self, row: usize, button: u32) {
        if row >= self.rows().len() {
            return;
        }
        self.animate();
        match (button, self.notes) {
            (OPEN, false) => {
                let moved_to = self.book.toggle_task(row).unwrap_or(row);
                let id = self.ids.remove(row);
                self.ids.insert(moved_to, id);
                self.ticked = Some(id);
                self.editing = None;
            }
            (COPY, _) => platform::set_clipboard(self.rows()[row]),
            (REMOVE, notes) => {
                self.ids.remove(row);
                self.removed = Some(if notes {
                    Removed::Note(row, self.book.notes.remove(row))
                } else {
                    Removed::Task(row, self.book.tasks.remove(row))
                });
                if self.editing.take().is_some() {
                    self.input.take();
                }
            }
            _ => {
                let text = self.rows()[row].to_string();
                self.input.set(&text);
                self.editing = Some(row);
                return;
            }
        }
        self.save();
    }

    fn undo(&mut self) {
        self.animate();
        let id = self.new_id();
        match self.removed.take() {
            Some(Removed::Task(row, task)) => {
                self.ids.insert(row, id);
                self.book.tasks.insert(row, task);
            }
            Some(Removed::Note(row, note)) => {
                self.ids.insert(row, id);
                self.book.notes.insert(row, note);
            }
            None => return,
        }
        self.save();
    }

    fn paint_tabs(&self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let mut x = frame.x + p.px(PAD);
        let (top, height) = (frame.y + p.px(8.0), p.px(26.0));
        for (action, active, label) in [(TASKS, !self.notes, "To-do"), (NOTES, self.notes, "Catatan")] {
            let face = if active { Face::Strong } else { Face::Text };
            let width = theme.measure(face, 12.5, label) + p.px(16.0);
            let tab = Area::new(x, top, width, height);
            let hover = p.hit(tab, action);
            if active || hover {
                p.canvas.fill(tab, p.px(7.0), theme.ink(if active { 0x16 } else { 0x0C }));
            }
            p.text((face, 12.5), label, tab, theme.ink(if active { 0xFF } else { 0x9C }), DT_CENTER);
            x += width + p.px(4.0);
        }
        let total = self.book.tasks.len();
        if !self.notes && total > 0 {
            let done = total - self.book.open_tasks();
            let centre = (frame.x + frame.w - p.px(PAD + 9.0), top + height / 2.0);
            p.canvas.ring(centre, p.px(7.5), p.px(2.5), 1.0, theme.ink(0x20));
            let accent = p.accent();
            p.canvas.ring(centre, p.px(7.5), p.px(2.5), done as f32 / total as f32, accent);
            let label = Area::new(centre.0 - p.px(74.0), top, p.px(60.0), height);
            p.text((Face::Text, 11.5), &format!("{done}/{total}"), label, theme.ink(0x9C), DT_RIGHT);
        }
    }

    fn paint_input(&self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let field = Area::new(frame.x + p.px(PAD), frame.y + p.px(40.0), frame.w - p.px(2.0 * PAD), p.px(31.0));
        p.hit(field, FIELD);
        p.canvas.fill(field, p.px(8.0), theme.ink(0x10));

        let ready = !self.input.text.trim().is_empty();
        let submit = Area::new(field.x + field.w - p.px(27.0), field.y + p.px(4.0), p.px(23.0), p.px(23.0));
        let hover = p.hit(submit, SUBMIT);
        if ready {
            p.brand(submit, p.px(6.0));
            if hover {
                p.canvas.fill(submit, p.px(6.0), 0x28FFFFFF);
            }
        }
        let glyph = if self.editing.is_some() { '\u{E73E}' } else { '\u{E710}' };
        p.icon(glyph, 11.0, submit, if ready { 0xFFFFFFFF } else { theme.ink(0x50) });

        let text = Area::new(field.x + p.px(10.0), field.y, submit.x - field.x - p.px(16.0), field.h);
        let measure = |s: &str| theme.measure(Face::Text, TEXT_SIZE, s);
        let (visible, caret) = self.input.visible(text.w, measure);
        if self.input.text.is_empty() {
            let hint = if self.notes { "Catatan baru…" } else { "Tugas baru…" };
            p.text((Face::Text, TEXT_SIZE), hint, text, theme.ink(0x68), DT_LEFT);
        } else {
            if self.input.all {
                let width = measure(visible).min(text.w);
                let mark = Area::new(text.x, field.y + p.px(7.0), width, p.px(17.0));
                let accent = p.accent();
                p.canvas.fill(mark, p.px(2.0), accent & 0x60FF_FFFF);
            }
            p.canvas.text(theme.font(Face::Text, TEXT_SIZE), visible, text, theme.ink(0xFF), DT_LEFT);
        }
        if self.caret_on {
            let accent = p.accent();
            let caret = Area::new((text.x + caret).round(), field.y + p.px(8.0), p.px(1.5).round().max(1.0), p.px(15.0));
            p.canvas.fill(caret, 0.0, accent);
        }
    }

    fn paint_row(&self, p: &mut Painter, a: Area, row: usize, shown: f32) {
        let theme = p.theme;
        let id = |button| ROWS + row as u32 * PER_ROW + button;
        let hover = p.hit(a, id(OPEN)) || p.hover.is_some_and(|h| h >= id(0) && h < id(PER_ROW));
        if hover || self.editing == Some(row) {
            p.canvas.fill(a, p.px(7.0), theme.ink(if hover { 0x0E } else { 0x0A }));
        }
        let fade = |color: u32| ((color >> 24) as f32 * shown) as u32 * 0x100_0000 | color & 0xFF_FFFF;
        let done = !self.notes && self.book.tasks[row].done;
        // Seberapa jauh centangnya sudah terisi, untuk baris yang baru saja diklik.
        let turning = if self.ticked == Some(self.ids[row]) { self.progress() } else { 1.0 };
        let filled = if done { turning } else { 1.0 - turning };
        let mut left = a.x + p.px(8.0);
        if !self.notes {
            let radius = p.px(6.5);
            let centre = (left + radius, a.y + p.px(ROW_PAD + 8.5));
            p.canvas.ring(centre, radius, p.px(1.3), 1.0, fade(theme.ink(if hover { 0xB0 } else { 0x60 })));
            if filled > 0.0 {
                p.brand(Area::circle(centre.0, centre.1, radius * filled), radius);
                if filled > 0.6 {
                    p.icon('\u{E73E}', 8.0, Area::circle(centre.0, centre.1, radius), 0xFFFFFFFF);
                }
            }
            left += p.px(20.0);
        }
        let text = self.rows()[row].to_string();
        let area = Area::new(left, a.y + p.px(ROW_PAD), self.text_width(theme), a.h - p.px(ROW_PAD));
        let ink = theme.ink((0xEC as f32 - 0x84 as f32 * filled) as u32);
        p.canvas.paragraph(theme.font(Face::Text, TEXT_SIZE), &text, area, fade(ink));
        if filled > 0.0 {
            // Tugas yang dilipat cukup diredupkan, karena coretan satu garis akan meleset.
            let line = theme.paragraph_height(Face::Text, TEXT_SIZE, "A", area.w);
            if theme.paragraph_height(Face::Text, TEXT_SIZE, &text, area.w) < line * 1.5 {
                let width = theme.measure(Face::Text, TEXT_SIZE, &text).min(area.w) * filled;
                let strike = Area::new(left, (area.y + line * 0.56).round(), width, p.px(1.0).round().max(1.0));
                p.canvas.fill(strike, 0.0, theme.ink(0x68));
            }
        }
        if hover {
            let mut buttons = vec![('\u{E74D}', REMOVE), ('\u{E70F}', EDIT)];
            if self.notes {
                buttons.push(('\u{E8C8}', COPY));
            }
            let size = 23.0;
            let width = p.px(size * buttons.len() as f32 + 4.0);
            // Menutupi ujung teks di belakang tombol.
            let back = if theme.is_light() { 0xFFEDEDEF } else { 0xFF2A2B31 };
            p.canvas.fill(Area::new(a.x + a.w - width, a.y, width, a.h), p.px(7.0), back);
            for ((glyph, button), at) in buttons.into_iter().zip(1..) {
                let x = a.x + a.w - p.px(size * at as f32 + 2.0);
                p.icon_button(glyph, Area::new(x, a.y + p.px(2.5), p.px(size - 1.0), p.px(size - 1.0)), id(button));
            }
        }
    }

    fn paint_footer(&self, p: &mut Painter, frame: Area) {
        let row = Area::new(frame.x + p.px(PAD), frame.y + frame.h - p.px(FOOTER - 2.0), frame.w - p.px(2.0 * PAD), p.px(22.0));
        let accent = p.accent();
        let button = |p: &Painter, width: f32| Area { x: row.x + row.w - p.px(width), w: p.px(width), ..row };
        if self.removed.is_some() {
            let label = Area { x: row.x + p.px(8.0), ..row };
            p.text((Face::Text, 11.5), "Dihapus", label, p.theme.ink(0x90), DT_LEFT);
            p.button("Urungkan", button(p, 66.0), accent, UNDO);
        } else {
            p.button("Bersihkan yang selesai", button(p, 134.0), accent, CLEAR);
        }
    }
}

impl Panel for TodoPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let bottom = if self.has_footer() { FOOTER } else { BOTTOM };
        (theme.px(WIDTH).round(), (theme.px(LIST_TOP + bottom) + self.list_height(theme)).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        self.paint_tabs(p, frame);
        self.paint_input(p, frame);

        let heights = self.heights(theme);
        let list = Area::new(frame.x + p.px(PAD), frame.y + p.px(LIST_TOP), frame.w - p.px(2.0 * PAD), self.list_height(theme));
        self.overflow = (heights.iter().sum::<f32>() - list.h).max(0.0);
        self.scroll = self.scroll.clamp(0.0, self.overflow).round();
        if heights.is_empty() {
            let text = if self.notes { "Belum ada catatan" } else { "Belum ada tugas" };
            p.text((Face::Text, 12.0), text, list, theme.ink(0x68), DT_CENTER);
        }
        p.clip(Some(list));
        let progress = self.progress();
        let mut drawn = Vec::with_capacity(heights.len());
        let mut y = -self.scroll;
        for (row, height) in heights.into_iter().enumerate() {
            let id = self.ids[row];
            let before = self.motion.as_ref().map(|m| m.rows.iter().find(|r| r.0 == id).map(|r| r.1));
            let (at, shown) = match before {
                Some(Some(old)) => (old + (y - old) * progress, 1.0),
                // Baris baru muncul pelan dari sedikit di atas tempatnya.
                Some(None) => (y - p.px(6.0) * (1.0 - progress), progress),
                None => (y, 1.0),
            };
            drawn.push((id, at));
            if at + height > 0.0 && at < list.h {
                self.paint_row(p, Area { y: list.y + at, h: height - p.px(2.0), ..list }, row, shown);
            }
            y += height;
        }
        self.drawn = (drawn, list.h);
        p.clip(None);
        if self.overflow > 0.0 {
            let tall = list.h * list.h / (list.h + self.overflow);
            let top = list.y + (list.h - tall) * self.scroll / self.overflow;
            let thumb = Area::new(frame.x + frame.w - p.px(6.0), top, p.px(3.0), tall);
            p.canvas.fill(thumb, thumb.w, theme.ink(0x40));
        }
        if self.has_footer() {
            self.paint_footer(p, frame);
        }
        if progress >= 1.0 {
            (self.motion, self.ticked) = (None, None);
        }
    }

    fn moving(&self) -> bool {
        self.motion.is_some()
    }

    fn click(&mut self, action: u32) -> Response {
        self.caret_on = true;
        match action {
            TASKS => self.switch(false),
            NOTES => self.switch(true),
            SUBMIT => self.submit(),
            CLEAR => {
                self.animate();
                self.ids.truncate(self.book.open_tasks());
                self.book.clear_done();
                self.editing = None;
                self.save();
            }
            UNDO => self.undo(),
            id if id >= ROWS => self.click_row(((id - ROWS) / PER_ROW) as usize, (id - ROWS) % PER_ROW),
            _ => {}
        }
        Response::Stay
    }

    fn key(&mut self, key: Key) {
        self.caret_on = true;
        match key {
            Key::Enter => self.submit(),
            key => self.input.key(key),
        }
    }

    fn typed(&mut self, character: char) {
        self.caret_on = true;
        self.input.typed(character);
        if self.input.text.is_empty() {
            self.editing = None;
        }
    }

    fn scroll(&mut self, pixels: f32) {
        self.scroll = (self.scroll + pixels).clamp(0.0, self.overflow);
    }

    fn blink(&mut self) -> bool {
        self.caret_on = !self.caret_on;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::render;
    use super::*;

    fn write(panel: &mut TodoPanel, text: &str) {
        text.chars().for_each(|c| panel.typed(c));
        panel.key(Key::Enter);
    }

    fn row(index: u32, button: u32) -> u32 {
        ROWS + index * PER_ROW + button
    }

    #[test]
    fn add_check_edit_delete_and_undo() {
        let mut panel = TodoPanel::with(Notebook::default());
        write(&mut panel, "  ");
        assert!(panel.book.tasks.is_empty());
        write(&mut panel, "beli susu");
        write(&mut panel, "bayar listrik");
        panel.click(row(0, OPEN));
        assert_eq!(panel.rows(), ["bayar listrik", "beli susu"]);

        panel.click(row(0, EDIT));
        panel.typed('!');
        panel.key(Key::Enter);
        assert_eq!(panel.rows()[0], "bayar listrik!");
        panel.click(row(0, REMOVE));
        assert_eq!(panel.rows(), ["beli susu"]);
        panel.click(UNDO);
        assert_eq!(panel.rows(), ["bayar listrik!", "beli susu"]);
        panel.click(CLEAR);
        assert_eq!(panel.rows(), ["bayar listrik!"]);

        panel.click(NOTES);
        write(&mut panel, "wifi kos: 1234");
        assert_eq!(panel.rows(), ["wifi kos: 1234"]);
        assert_eq!(panel.book.tasks.len(), 1);
        panel.click(row(9, REMOVE));
    }

    #[test]
    fn row_ids_follow_their_tasks() {
        let mut panel = TodoPanel::with(Notebook::default());
        for text in ["a", "b", "c"] {
            write(&mut panel, text);
        }
        let named = |p: &TodoPanel| p.rows().iter().map(|t| t.to_string()).zip(p.ids.clone()).collect::<std::collections::BTreeMap<_, _>>();
        let before = named(&panel);
        panel.click(row(0, OPEN));
        panel.click(row(1, OPEN));
        panel.click(row(2, OPEN));
        assert_eq!(named(&panel), before);
        panel.click(row(1, REMOVE));
        panel.click(UNDO);
        panel.click(CLEAR);
        panel.click(NOTES);
        write(&mut panel, "x");
        assert_eq!(panel.ids.len(), 1);
        render(&mut panel, None);
    }

    #[test]
    fn long_lists_scroll_and_stay_inside_the_frame() {
        let mut book = Notebook::default();
        for i in 0..40 {
            book.add_task(&format!("tugas nomor {i} dengan keterangan yang cukup panjang sampai harus dilipat"));
        }
        let mut panel = TodoPanel::with(book);
        let (hits, size) = render(&mut panel, None);
        assert!(size.1 <= LIST_TOP + LIST_MAX + FOOTER + 1.0);
        assert!(hits.iter().all(|(a, _)| a.x >= 0.0 && a.x + a.w <= size.0 && a.y + a.h <= size.1));
        assert!(hits.iter().any(|h| h.1 == row(0, OPEN)) && !hits.iter().any(|h| h.1 == row(39, OPEN)));
        panel.scroll(1e9);
        let (hits, _) = render(&mut panel, Some(row(39, OPEN)));
        assert!(hits.iter().any(|h| h.1 == row(39, REMOVE)) && !hits.iter().any(|h| h.1 == row(0, OPEN)));
    }
}
