//! Daftar to-do dan catatan.

use super::input::Input;
use super::{Key, Painter, Panel, Response, ease};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::platform;
use crate::render::{BRAND, Face, Theme};
use crate::store::{Notebook, Task, due_label, now};
use crate::when::{self, Found, Repeat};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const TASKS: u32 = 1;
const NOTES: u32 = 2;
const SUBMIT: u32 = 3;
const CLEAR: u32 = 4;
const UNDO: u32 = 5;
const FIELD: u32 = 6;
/// Membuang waktu yang terbaca dari tulisan.
const NO_DUE: u32 = 7;
/// Id di atas ini berarti `ROWS + baris * PER_ROW + tombol`.
const ROWS: u32 = 1000;
const PER_ROW: u32 = 4;
const OPEN: u32 = 0;
const EDIT: u32 = 1;
const REMOVE: u32 = 2;
/// Menyalin catatan, atau memilih tugas yang sedang difokuskan.
const SIDE: u32 = 3;

// Ukuran pada skala 100%.
const WIDTH: f32 = 280.0;
const PAD: f32 = 10.0;
const LIST_TOP: f32 = 77.0;
/// Baris waktu di bawah kotak ketik.
const WHEN: f32 = 27.0;
/// Baris waktu di bawah nama tugas.
const DUE: f32 = 15.0;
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
    /// Waktu milik tugas yang sedang diedit.
    due: Option<(i64, Repeat)>,
    /// Waktu yang terbaca dari tulisan ditolak, jadi tulisannya dipakai apa adanya.
    plain: bool,
    /// Kapan file terakhir ditulis atau dibaca panel ini.
    stamp: Option<SystemTime>,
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
            due: None,
            plain: false,
            stamp: Notebook::modified(),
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

    #[cfg(test)]
    pub fn example() -> Self {
        let (mut book, now) = (Notebook::default(), now());
        for text in ["tiap hari jam 7 malam minum vitamin", "besok jam 9 kirim laporan", "Beli susu", "5 februari perpanjang STNK motor dan sekalian cek asuransinya"] {
            book.add_written(text, now);
        }
        book.tasks[2].set_due(Some((now - 200, Repeat::Never)));
        book.focus_on(1);
        book.credit(6000, 4);
        let mut panel = Self::with(book);
        "senin jam 10 rapat tim".chars().for_each(|c| panel.typed(c));
        panel
    }

    /// Waktu yang terbaca dari yang sedang diketik.
    fn found(&self) -> Option<Found> {
        if self.notes || self.plain { None } else { when::read(&self.input.text, now()) }
    }

    /// Waktu yang akan dipakai kalau sekarang disimpan.
    fn chosen(&self) -> Option<(i64, Repeat)> {
        self.found().map(|f| (f.due, f.repeat)).or(self.due)
    }

    fn list_top(&self) -> f32 {
        if self.chosen().is_some() { LIST_TOP + WHEN } else { LIST_TOP }
    }

    fn stop_editing(&mut self) {
        (self.editing, self.due, self.plain) = (None, None, false);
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

    /// Waktu fokus yang tercatat di tugas ini.
    fn focus_text(task: &Task) -> Option<String> {
        match (task.active, task.focus_label()) {
            (true, Some(time)) => Some(format!("Difokuskan · {time}")),
            (true, None) => Some("Difokuskan".into()),
            (false, time) => time,
        }
    }

    fn heights(&self, theme: &Theme) -> Vec<f32> {
        let width = self.text_width(theme);
        let height = |text| theme.paragraph_height(Face::Text, TEXT_SIZE, text, width) + theme.px(2.0 * ROW_PAD + 2.0);
        let timed = |row: usize| !self.notes && (self.book.tasks[row].due().is_some() || Self::focus_text(&self.book.tasks[row]).is_some());
        let due = |row| if timed(row) { theme.px(DUE) } else { 0.0 };
        self.rows().into_iter().enumerate().map(|(row, text)| (height(text) + due(row)).ceil()).collect()
    }

    fn list_height(&self, theme: &Theme) -> f32 {
        let rows = self.heights(theme).iter().sum::<f32>();
        let target = if rows == 0.0 { theme.px(EMPTY) } else { rows.min(theme.px(LIST_MAX)) };
        let from = self.motion.as_ref().map_or(target, |m| m.list);
        from + (target - from) * self.progress()
    }

    fn save(&mut self) {
        // Pengujian tidak boleh menyentuh file sungguhan.
        if !cfg!(test) {
            self.book.save();
            self.stamp = Notebook::modified();
        }
    }

    fn switch(&mut self, notes: bool) {
        if self.notes != notes {
            self.notes = notes;
            (self.removed, self.scroll) = (None, 0.0);
            self.stop_editing();
            self.input.take();
            self.renumber();
            self.motion = None;
        }
    }

    fn submit(&mut self) {
        let (due, found) = (self.chosen(), self.found());
        let written = self.input.take();
        let text = found.map_or(written.trim().to_string(), |f| f.rest);
        let editing = self.editing;
        self.stop_editing();
        if text.is_empty() {
            return;
        }
        self.removed = None;
        self.animate();
        let id = self.new_id();
        match (editing, self.notes) {
            (Some(row), true) if row < self.book.notes.len() => self.book.notes[row] = text,
            (Some(row), false) if row < self.book.tasks.len() => {
                self.book.tasks[row].text = text;
                self.book.tasks[row].set_due(due);
            }
            (_, true) => {
                self.book.notes.insert(0, text);
                self.ids.insert(0, id);
                self.scroll = 0.0;
            }
            (_, false) => {
                self.ids.insert(self.book.open_tasks(), id);
                let mut task = Task { text, ..Task::default() };
                task.set_due(due);
                self.book.add(task);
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
                let moved_to = self.book.toggle_task(row, now()).unwrap_or(row);
                let id = self.ids.remove(row);
                self.ids.insert(moved_to, id);
                self.ticked = Some(id);
                self.stop_editing();
            }
            (SIDE, true) => platform::set_clipboard(self.rows()[row]),
            (SIDE, false) => self.book.focus_on(row),
            (REMOVE, notes) => {
                self.ids.remove(row);
                self.removed = Some(if notes {
                    Removed::Note(row, self.book.notes.remove(row))
                } else {
                    Removed::Task(row, self.book.tasks.remove(row))
                });
                if self.editing.is_some() {
                    self.input.take();
                    self.stop_editing();
                }
            }
            _ => {
                let text = self.rows()[row].to_string();
                self.input.set(&text);
                self.stop_editing();
                self.editing = Some(row);
                if !self.notes {
                    let task = &self.book.tasks[row];
                    self.due = task.due().map(|due| (due, task.repeat));
                }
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
        p.icon(glyph, 11.0, submit, if ready { p.canvas.on(BRAND) } else { theme.ink(0x50) });

        let text = Area::new(field.x + p.px(10.0), field.y, submit.x - field.x - p.px(16.0), field.h);
        let hint = if self.notes { "Catatan baru…" } else { "Tugas baru, mis. besok jam 9 rapat" };
        self.input.paint(p, text, TEXT_SIZE, hint, self.caret_on);
    }

    /// Waktu yang akan disimpan, dengan tombol untuk membuangnya.
    fn paint_when(&self, p: &mut Painter, frame: Area) {
        let Some((due, repeat)) = self.chosen() else { return };
        let theme = p.theme;
        let text = due_label(due, repeat, now());
        let room = frame.w - p.px(2.0 * PAD);
        let width = (theme.measure(Face::Text, 11.5, &text) + p.px(52.0)).min(room);
        let chip = Area::new(frame.x + p.px(PAD), frame.y + p.px(LIST_TOP - 1.0), width, p.px(22.0));
        let accent = p.accent();
        p.canvas.fill(chip, p.px(7.0), accent & 0x28FF_FFFF);
        p.icon('\u{EA8F}', 11.0, Area { w: p.px(26.0), ..chip }, accent);
        p.text((Face::Text, 11.5), &text, Area { x: chip.x + p.px(25.0), w: chip.w - p.px(50.0), ..chip }, theme.ink(0xF0), DT_LEFT);
        let side = p.px(20.0);
        p.icon_button('\u{E711}', Area::new(chip.x + chip.w - side - p.px(2.0), chip.y + p.px(1.0), side, side), NO_DUE);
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
        let due = if self.notes { None } else { self.book.tasks[row].due() };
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
                    p.icon('\u{E73E}', 8.0, Area::circle(centre.0, centre.1, radius), p.canvas.on(BRAND));
                }
            }
            left += p.px(20.0);
        }
        let text = self.rows()[row].to_string();
        let area = Area::new(left, a.y + p.px(ROW_PAD), self.text_width(theme), a.h - p.px(ROW_PAD));
        let ink = theme.ink((0xEC as f32 - 0x84 as f32 * filled) as u32);
        p.canvas.paragraph(theme.font(Face::Text, TEXT_SIZE), &text, area, fade(ink));
        let focus = if self.notes { None } else { Self::focus_text(&self.book.tasks[row]) };
        let mut x = left;
        if let Some(due) = due {
            let now = now();
            let late = !done && due < now;
            let ink = match (late, theme.is_light()) {
                (true, true) => 0xFFC42B1C,
                (true, false) => 0xFFFF8A7A,
                _ => theme.ink(if done { 0x58 } else { 0x98 }),
            };
            let line = Area::new(left, a.y + a.h - p.px(DUE + 4.0), area.w, p.px(DUE));
            p.icon('\u{EA8F}', 9.0, Area { w: p.px(10.0), ..line }, fade(ink));
            let label = due_label(due, self.book.tasks[row].repeat, now);
            p.text((Face::Text, 11.0), &label, Area { x: line.x + p.px(15.0), w: line.w - p.px(15.0), ..line }, fade(ink), DT_LEFT);
            x += p.px(26.0) + theme.measure(Face::Text, 11.0, &label);
        }
        if let Some(focus) = focus {
            let ink = if self.book.tasks[row].active { p.accent() } else { theme.ink(if done { 0x58 } else { 0x98 }) };
            let line = Area::new(x, a.y + a.h - p.px(DUE + 4.0), left + area.w - x, p.px(DUE));
            p.icon('\u{E916}', 9.0, Area { w: p.px(10.0), ..line }, fade(ink));
            p.text((Face::Text, 11.0), &focus, Area { x: line.x + p.px(15.0), w: line.w - p.px(15.0), ..line }, fade(ink), DT_LEFT);
        }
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
            if self.notes || !done {
                buttons.push((if self.notes { '\u{E8C8}' } else { '\u{E916}' }, SIDE));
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
        (theme.px(WIDTH).round(), (theme.px(self.list_top() + bottom) + self.list_height(theme)).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        self.paint_tabs(p, frame);
        self.paint_input(p, frame);
        self.paint_when(p, frame);

        let heights = self.heights(theme);
        let list = Area::new(frame.x + p.px(PAD), frame.y + p.px(self.list_top()), frame.w - p.px(2.0 * PAD), self.list_height(theme));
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
                self.stop_editing();
                self.save();
            }
            UNDO => self.undo(),
            NO_DUE if self.found().is_some() => self.plain = true,
            NO_DUE => self.due = None,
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
            self.stop_editing();
        }
    }

    /// Pengingat atau jendela pengaturan bisa mengubah filenya selagi panel ini terbuka.
    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let stamp = Notebook::modified();
        if cfg!(test) || stamp == self.stamp || self.editing.is_some() {
            return false;
        }
        self.stamp = stamp;
        let Ok(book) = Notebook::load() else { return false };
        if self.book == book {
            return false;
        }
        self.book = book;
        (self.removed, self.motion) = (None, None);
        self.renumber();
        true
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
    fn written_times_become_reminders() {
        let mut panel = TodoPanel::with(Notebook::default());
        let plain = panel.size(&Theme::new(96, false)).1;
        "besok jam 9 rapat".chars().for_each(|c| panel.typed(c));
        assert!(panel.size(&Theme::new(96, false)).1 > plain);
        assert!(render(&mut panel, None).0.iter().any(|h| h.1 == NO_DUE));
        panel.key(Key::Enter);
        let due = (crate::store::today() + 1) * 1440 + 540;
        assert_eq!((panel.rows()[0], panel.book.tasks[0].due()), ("rapat", Some(due)));
        // Mengganti nama tidak menghilangkan waktunya, tapi bisa dibuang atau diganti.
        panel.click(row(0, EDIT));
        write(&mut panel, " tim");
        assert_eq!((panel.rows()[0], panel.book.tasks[0].due()), ("rapat tim", Some(due)));
        panel.click(row(0, EDIT));
        write(&mut panel, " tiap hari jam 7 malam");
        assert_eq!((panel.rows()[0], panel.book.tasks[0].repeat), ("rapat tim", Repeat::Daily));
        panel.click(row(0, EDIT));
        panel.click(NO_DUE);
        panel.key(Key::Enter);
        assert_eq!(panel.book.tasks[0].due(), None);
        "besok bayar".chars().for_each(|c| panel.typed(c));
        panel.click(NO_DUE);
        panel.key(Key::Enter);
        assert_eq!((panel.rows()[1], panel.book.tasks[1].due()), ("besok bayar", None));
        render(&mut panel, None);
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
