//! Riwayat salinan: cari, saring, lalu klik untuk menempelnya di aplikasi yang tadi dipakai.

use super::input::Input;
use super::{Key, Painter, Panel, Response};
use crate::canvas::Area;
use crate::clips::{Board, Clip, Job, Kind, Recorder};
use crate::config::Config;
use crate::modules::Module;
use crate::modules::clipboard::{file_name, summary};
use crate::render::{Face, Theme};
use crate::store::{ago, now};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const CLEAR: u32 = 1;
const FIELD: u32 = 2;
const SETTINGS: u32 = 3;
const FILTERS: u32 = 10;
/// Id di atas ini berarti `ROWS + baris * PER_ROW + tombol`.
const ROWS: u32 = 1000;
const PER_ROW: u32 = 4;
const PASTE: u32 = 0;
const PIN: u32 = 1;
const COPY: u32 = 2;
const REMOVE: u32 = 3;

// Ukuran pada skala 100%.
const WIDTH: f32 = 330.0;
const PAD: f32 = 10.0;
const LIST_TOP: f32 = 106.0;
const LIST_MAX: f32 = 372.0;
const EMPTY: f32 = 84.0;
const FOOTER: f32 = 32.0;
const TEXT_SIZE: f32 = 12.5;
const ROW_PAD: f32 = 6.0;
const META: f32 = 15.0;
const THUMB: (f32, f32) = (190.0, 76.0);
/// Baris yang dihitung sekaligus. Bertambah saat digulir sampai bawah.
const PAGE: usize = 60;

const NAMES: [&str; 5] = ["Semua", "Teks", "Gambar", "File", "Disematkan"];

pub struct ClipboardPanel {
    board: Board,
    recorder: Option<Recorder>,
    /// Shortcut untuk menempel yang terakhir, sebagai petunjuk.
    shortcut: String,
    clips: Arc<Vec<Clip>>,
    /// Banyaknya gambar kecil yang sudah siap saat terakhir digambar.
    ready: usize,
    failed: bool,
    filter: usize,
    search: Input,
    /// Nomor salinan yang cocok, dibatasi `limit`.
    shown: Vec<usize>,
    limit: usize,
    heights: RefCell<Vec<f32>>,
    /// Baris yang dipilih dengan tombol panah.
    selected: usize,
    asked: HashSet<String>,
    scroll: f32,
    overflow: f32,
    /// Gulir sampai baris terpilih terlihat.
    follow: bool,
    caret_on: bool,
    sure: bool,
    reply: Option<Response>,
    now: i64,
}

impl ClipboardPanel {
    pub fn new(board: Board, recorder: Option<Recorder>, shortcut: &str) -> Self {
        let (clips, failed) = {
            let shared = board.lock().unwrap();
            (shared.clips.clone(), shared.failed)
        };
        let mut panel = Self {
            board,
            recorder,
            shortcut: shortcut.into(),
            clips,
            ready: 0,
            failed,
            filter: 0,
            search: Input::default(),
            shown: Vec::new(),
            limit: PAGE,
            heights: RefCell::default(),
            selected: 0,
            asked: HashSet::new(),
            scroll: 0.0,
            overflow: 0.0,
            follow: false,
            caret_on: true,
            sure: false,
            reply: None,
            now: now(),
        };
        panel.sift();
        panel
    }

    fn send(&self, job: Job) {
        if let Some(recorder) = &self.recorder {
            recorder.send(job);
        }
    }

    /// Mencari yang cocok dengan saringan dan kotak pencarian.
    fn sift(&mut self) {
        let wanted = self.search.text.trim().to_lowercase();
        let fits = |clip: &Clip| {
            let kind = match self.filter {
                1 => clip.kind == Kind::Text,
                2 => clip.kind == Kind::Image,
                3 => clip.kind == Kind::Files,
                4 => clip.pinned,
                _ => true,
            };
            kind && (wanted.is_empty() || clip.text.to_lowercase().contains(&wanted))
        };
        self.shown = self.clips.iter().enumerate().filter(|(_, c)| fits(c)).map(|(i, _)| i).take(self.limit).collect();
        self.heights.borrow_mut().clear();
        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
    }

    fn restart(&mut self) {
        (self.limit, self.selected, self.scroll) = (PAGE, 0, 0.0);
        self.sift();
    }

    fn clip(&self, row: usize) -> Option<&Clip> {
        self.clips.get(*self.shown.get(row)?)
    }

    fn choose(&mut self, row: usize) -> Response {
        self.clip(row).map_or(Response::Stay, |clip| Response::Paste(clip.hash.clone()))
    }

    fn inner_width(theme: &Theme) -> f32 {
        theme.px(WIDTH - 2.0 * PAD - 16.0)
    }

    fn thumb(clip: &Clip, theme: &Theme) -> (f32, f32) {
        let (w, h) = (clip.pixels.0.max(1) as f32, clip.pixels.1.max(1) as f32);
        let scale = (theme.px(THUMB.0) / w).min(theme.px(THUMB.1) / h).min(1.0);
        ((w * scale).round().max(theme.px(12.0)), (h * scale).round().max(theme.px(12.0)))
    }

    /// Teks paling banyak dua baris, supaya daftarnya tetap mudah dipindai.
    fn lines(theme: &Theme, text: &str, width: f32) -> f32 {
        let line = theme.paragraph_height(Face::Text, TEXT_SIZE, "A", width);
        theme.paragraph_height(Face::Text, TEXT_SIZE, text, width).min(line * 2.0)
    }

    fn list_height(&self, theme: &Theme) -> f32 {
        let mut heights = self.heights.borrow_mut();
        if heights.len() != self.shown.len() {
            *heights = (0..self.shown.len())
                .filter_map(|row| self.clip(row))
                .map(|clip| {
                    let body = match clip.kind {
                        Kind::Image => Self::thumb(clip, theme).1,
                        _ => Self::lines(theme, &summary(clip), Self::inner_width(theme)),
                    };
                    (body + theme.px(2.0 * ROW_PAD + META + 4.0)).ceil()
                })
                .collect();
        }
        if heights.is_empty() { theme.px(EMPTY) } else { heights.iter().sum::<f32>().min(theme.px(LIST_MAX)) }
    }

    fn paint_head(&self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let row = Area::new(frame.x + p.px(PAD + 2.0), frame.y + p.px(9.0), frame.w - p.px(2.0 * PAD + 4.0), p.px(22.0));
        p.text((Face::Strong, 13.5), "Clipboard", row, theme.ink(0xFF), DT_LEFT);
        let side = p.px(22.0);
        p.icon_button('\u{E713}', Area::new(row.x + row.w - side + p.px(4.0), row.y, side, side), SETTINGS);
        let (text, ink) = match (&self.recorder, self.failed) {
            (None, _) => ("Tidak merekam".into(), 0xFFE08A1E),
            (_, true) => ("Gagal menyimpan".into(), 0xFFE0443A),
            _ => (format!("{} salinan", self.clips.len()), theme.ink(0x90)),
        };
        p.text((Face::Text, 11.5), &text, Area { w: row.w - side - p.px(2.0), ..row }, ink, DT_RIGHT);

        let field = Area::new(frame.x + p.px(PAD), frame.y + p.px(38.0), frame.w - p.px(2.0 * PAD), p.px(30.0));
        p.hit(field, FIELD);
        p.canvas.fill(field, p.px(8.0), theme.ink(0x10));
        p.icon('\u{E721}', 11.0, Area { w: p.px(30.0), ..field }, theme.ink(0x80));
        let text = Area { x: field.x + p.px(30.0), w: field.w - p.px(38.0), ..field };
        self.search.paint(p, text, TEXT_SIZE, "Cari yang pernah disalin", self.caret_on);

        let (mut x, top) = (field.x, frame.y + p.px(75.0));
        for (name, k) in NAMES.iter().zip(0..) {
            let active = self.filter == k as usize;
            let face = if active { Face::Strong } else { Face::Text };
            let chip = Area::new(x, top, theme.measure(face, 11.5, name) + p.px(16.0), p.px(24.0));
            let hover = p.hit(chip, FILTERS + k);
            if active || hover {
                p.canvas.fill(chip, p.px(7.0), theme.ink(if active { 0x18 } else { 0x0C }));
            }
            p.text((face, 11.5), name, chip, theme.ink(if active { 0xFF } else { 0x9C }), DT_CENTER);
            x += chip.w + p.px(3.0);
        }
    }

    fn paint_row(&mut self, p: &mut Painter, a: Area, row: usize) {
        let theme = p.theme;
        let Some(clip) = self.clip(row).cloned() else { return };
        let id = |button| ROWS + row as u32 * PER_ROW + button;
        let hover = p.hit(a, id(PASTE)) || p.hover.is_some_and(|h| h >= id(0) && h < id(PER_ROW));
        if hover || self.selected == row {
            p.canvas.fill(a, p.px(8.0), theme.ink(if hover { 0x12 } else { 0x0B }));
        }
        let body = Area::new(a.x + p.px(8.0), a.y + p.px(ROW_PAD), Self::inner_width(theme), a.h - p.px(2.0 * ROW_PAD + META + 2.0));
        let detail = match clip.kind {
            Kind::Image => {
                let (w, h) = Self::thumb(&clip, theme);
                let place = Area { w, h, ..body };
                let picture = self.board.lock().unwrap().pictures.get(&clip.hash).cloned();
                match picture {
                    Some(Some(picture)) => p.canvas.picture(place, p.px(5.0), &picture),
                    Some(None) => {
                        p.canvas.fill(place, p.px(5.0), theme.ink(0x10));
                        p.icon('\u{E783}', 14.0, place, theme.ink(0x80));
                    }
                    None => {
                        p.canvas.fill(place, p.px(5.0), theme.ink(0x10));
                        if self.asked.insert(clip.hash.clone()) {
                            self.send(Job::Picture(clip.hash.clone(), (w as u32, h as u32)));
                        }
                    }
                }
                format!("{} × {} · ", clip.pixels.0, clip.pixels.1)
            }
            Kind::Files => {
                let folder = clip.text.lines().next().and_then(|f| f.rsplit_once('\\')).map_or("", |f| f.0);
                p.canvas.paragraph(theme.font(Face::Text, TEXT_SIZE), &summary(&clip), body, theme.ink(0xF0));
                format!("{} · ", file_name(folder))
            }
            Kind::Text => {
                p.canvas.paragraph(theme.font(Face::Text, TEXT_SIZE), &summary(&clip), body, theme.ink(0xF0));
                if clip.size > 120 { format!("{} karakter · ", clip.size) } else { String::new() }
            }
        };
        let meta = Area::new(body.x, a.y + a.h - p.px(META + ROW_PAD - 1.0), body.w, p.px(META));
        let mut left = meta.x;
        if clip.pinned {
            let accent = p.accent();
            p.icon('\u{E718}', 9.0, Area { w: p.px(10.0), ..meta }, accent);
            left += p.px(15.0);
        }
        let age = ago(self.now - clip.at);
        p.text((Face::Text, 11.0), &format!("{detail}{age}"), Area { x: left, w: meta.w - (left - meta.x), ..meta }, theme.ink(0x90), DT_LEFT);
        if hover {
            let size = 24.0;
            let width = p.px(size * 3.0 + 6.0);
            // Menutupi ujung teks di belakang tombol.
            let back = if theme.is_light() { 0xFFE9E9EC } else { 0xFF2E2F36 };
            let tray = Area::new(a.x + a.w - width - p.px(3.0), a.y + p.px(3.0), width, p.px(size + 4.0));
            p.canvas.fill(tray, p.px(7.0), back);
            let pin = if clip.pinned { '\u{E77A}' } else { '\u{E718}' };
            for ((glyph, button), k) in [(pin, PIN), ('\u{E8C8}', COPY), ('\u{E74D}', REMOVE)].into_iter().zip(0..) {
                let x = tray.x + p.px(3.0 + size * k as f32);
                p.icon_button(glyph, Area::new(x, tray.y + p.px(2.0), p.px(size), p.px(size)), id(button));
            }
        }
    }
}

impl Panel for ClipboardPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        (theme.px(WIDTH).round(), (theme.px(LIST_TOP + FOOTER) + self.list_height(theme)).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        self.paint_head(p, frame);
        let height = self.list_height(theme);
        let list = Area::new(frame.x + p.px(PAD), frame.y + p.px(LIST_TOP), frame.w - p.px(2.0 * PAD), height);
        let heights = self.heights.borrow().clone();
        self.overflow = (heights.iter().sum::<f32>() - list.h).max(0.0);
        if std::mem::take(&mut self.follow) {
            let top: f32 = heights.iter().take(self.selected).sum();
            let bottom = top + heights.get(self.selected).copied().unwrap_or_default();
            self.scroll = self.scroll.min(top).max(bottom - list.h);
        }
        self.scroll = self.scroll.clamp(0.0, self.overflow).round();
        if heights.is_empty() {
            let (title, hint) = match (&self.recorder, self.clips.is_empty()) {
                (None, _) => ("Perekam clipboard sedang mati", "Nyalakan lewat klik kanan pada tombolnya"),
                (_, true) => ("Belum ada yang disalin", "Teks, gambar, dan file yang disalin muncul di sini"),
                _ => ("Tidak ada yang cocok", "Coba kata atau saringan lain"),
            };
            let half = Area { y: list.y + p.px(20.0), h: p.px(20.0), ..list };
            p.text((Face::Strong, 12.5), title, half, theme.ink(0xC8), DT_CENTER);
            p.text((Face::Text, 11.5), hint, Area { y: half.y + half.h, ..half }, theme.ink(0x88), DT_CENTER);
        }
        p.clip(Some(list));
        let mut y = -self.scroll;
        for (row, height) in heights.into_iter().enumerate() {
            if y + height > 0.0 && y < list.h {
                self.paint_row(p, Area { y: list.y + y, h: height - p.px(2.0), ..list }, row);
            }
            y += height;
        }
        p.clip(None);
        if self.overflow > 0.0 {
            let tall = (list.h * list.h / (list.h + self.overflow)).max(p.px(24.0));
            let top = list.y + (list.h - tall) * self.scroll / self.overflow;
            let thumb = Area::new(frame.x + frame.w - p.px(6.0), top, p.px(3.0), tall);
            p.canvas.fill(thumb, thumb.w, theme.ink(0x40));
        }
        let row = Area::new(frame.x + p.px(PAD + 2.0), frame.y + frame.h - p.px(FOOTER - 4.0), frame.w - p.px(2.0 * PAD), p.px(22.0));
        if !self.shortcut.is_empty() && self.recorder.is_some() {
            p.text((Face::Text, 11.0), &format!("{} menempel yang terakhir", self.shortcut), row, theme.ink(0x88), DT_LEFT);
        }
        if self.recorder.is_some() && self.clips.iter().any(|c| !c.pinned) {
            let (text, width, ink) = if self.sure { ("Yakin?", 60.0, 0xFFE0443A) } else { ("Hapus semua", 82.0, p.accent()) };
            p.button(text, Area { x: row.x + row.w - p.px(width), w: p.px(width), ..row }, ink, CLEAR);
        }
    }

    fn click(&mut self, action: u32) -> Response {
        self.caret_on = true;
        let sure = std::mem::take(&mut self.sure);
        match action {
            CLEAR if sure => self.send(Job::Clear),
            CLEAR => self.sure = true,
            SETTINGS => return Response::Settings(crate::modules::clipboard::ID),
            id if (FILTERS..FILTERS + NAMES.len() as u32).contains(&id) => {
                self.filter = (id - FILTERS) as usize;
                self.restart();
            }
            id if id >= ROWS => {
                let (row, button) = (((id - ROWS) / PER_ROW) as usize, (id - ROWS) % PER_ROW);
                let Some(hash) = self.clip(row).map(|c| c.hash.clone()) else { return Response::Stay };
                match button {
                    PASTE => return self.choose(row),
                    PIN => self.send(Job::Pin(hash)),
                    COPY => {
                        self.send(Job::Copy(hash));
                        return Response::Close;
                    }
                    _ => self.send(Job::Remove(hash)),
                }
            }
            _ => {}
        }
        Response::Stay
    }

    fn key(&mut self, key: Key) {
        (self.caret_on, self.sure) = (true, false);
        match key {
            Key::Enter => self.reply = Some(self.choose(self.selected)),
            Key::Up | Key::Down => {
                let last = self.shown.len().saturating_sub(1);
                self.selected = if key == Key::Up { self.selected.saturating_sub(1) } else { (self.selected + 1).min(last) };
                self.follow = true;
                if self.selected == last {
                    self.more();
                }
            }
            key => {
                self.search.key(key);
                if key == Key::Delete {
                    self.restart();
                }
            }
        }
    }

    fn reply(&mut self) -> Response {
        self.reply.take().unwrap_or(Response::Stay)
    }

    fn typed(&mut self, character: char) {
        (self.caret_on, self.sure) = (true, false);
        let before = self.search.text.clone();
        self.search.typed(character);
        if self.search.text != before {
            self.restart();
        }
    }

    fn scroll(&mut self, pixels: f32) {
        self.scroll = (self.scroll + pixels).clamp(0.0, self.overflow);
        if self.scroll >= self.overflow {
            self.more();
        }
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let shared = self.board.lock().unwrap();
        let (clips, ready, failed) = (shared.clips.clone(), shared.pictures.len(), shared.failed);
        drop(shared);
        let now = now();
        let listed = !Arc::ptr_eq(&clips, &self.clips);
        let changed = listed || (ready, failed, now) != (self.ready, self.failed, self.now);
        (self.ready, self.failed, self.now) = (ready, failed, now);
        if listed {
            self.clips = clips;
            self.sift();
        }
        changed
    }

    fn blink(&mut self) -> bool {
        self.caret_on = !self.caret_on;
        true
    }
}

impl ClipboardPanel {
    fn more(&mut self) {
        if self.shown.len() == self.limit {
            self.limit += PAGE;
            self.sift();
        }
    }
}

impl Drop for ClipboardPanel {
    /// Gambar kecilnya tidak perlu memakan memori selama pop-upnya tertutup.
    fn drop(&mut self) {
        self.board.lock().unwrap().pictures.clear();
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::tests::render;
    use super::*;
    use crate::clips::Shared;
    use crate::cover::Picture;
    use std::sync::Mutex;
    use std::sync::mpsc::Receiver;

    fn clip(kind: Kind, text: &str, ago: i64, pinned: bool) -> Clip {
        let size = if kind == Kind::Files { text.lines().count() } else { text.len() } as u64;
        Clip { hash: format!("{kind:?}{text}"), kind, at: now() - ago, text: text.into(), size, pixels: (1920, 1080), pinned, apart: false }
    }

    pub fn example() -> (ClipboardPanel, Receiver<Job>) {
        let long = "Rapat dipindah ke hari Kamis jam 10 pagi, tolong kabari semua orang dan siapkan laporan bulan lalu. ".repeat(3);
        let clips = vec![
            clip(Kind::Text, "https://github.com/rust-lang/rust", 0, false),
            clip(Kind::Image, "", 4, false),
            clip(Kind::Text, &long, 25, true),
            clip(Kind::Files, "D:\\Kerja\\laporan akhir.pdf\nD:\\Kerja\\data.xlsx\nD:\\Kerja\\foto.jpg", 130, false),
            clip(Kind::Text, "0812-0000-0000", 3000, false),
        ];
        let pixels = (0..190 * 107u32).map(|k| 0xFF20_3040 + (k % 190) * 0x1_0000 / 2 * 2 + k / 190).collect();
        let pictures = [(clips[1].hash.clone(), Some(Arc::new(Picture { side: 190, pixels })))].into_iter().collect();
        let (recorder, inbox) = Recorder::fake();
        let board = Arc::new(Mutex::new(Shared { clips: Arc::new(clips), pictures, failed: false }));
        (ClipboardPanel::new(board, Some(recorder), "Ctrl+Alt+V"), inbox)
    }

    fn row(index: u32, button: u32) -> u32 {
        ROWS + index * PER_ROW + button
    }

    fn pasted(response: Response) -> String {
        if let Response::Paste(hash) = response { hash } else { "tidak menempel".into() }
    }

    #[test]
    fn search_filter_and_keys_pick_the_right_copy() {
        let (mut panel, _inbox) = example();
        assert!(pasted(panel.click(row(0, PASTE))).ends_with("rust"));
        "KAMIS".chars().for_each(|c| panel.typed(c));
        assert_eq!(panel.shown, [2]);
        panel.key(Key::Enter);
        assert!(pasted(panel.reply()).contains("Rapat"));
        assert!(matches!(panel.reply(), Response::Stay));
        (0..5).for_each(|_| panel.typed('\u{8}'));
        panel.key(Key::Down);
        panel.key(Key::Down);
        panel.key(Key::Down);
        panel.key(Key::Up);
        assert_eq!(panel.selected, 2);
        panel.click(FILTERS + 3);
        assert_eq!((panel.shown.as_slice(), panel.selected), (&[3][..], 0));
        panel.click(FILTERS + 4);
        assert_eq!(panel.shown, [2]);
        "zzz".chars().for_each(|c| panel.typed(c));
        panel.key(Key::Enter);
        assert!(matches!(panel.reply(), Response::Stay));
    }

    #[test]
    fn rows_have_buttons_and_clearing_asks_first() {
        let (mut panel, inbox) = example();
        let (hits, size) = render(&mut panel, Some(row(1, PASTE)));
        for button in [PASTE, PIN, COPY, REMOVE] {
            assert!(hits.iter().any(|h| h.1 == row(1, button)));
        }
        assert!(hits.iter().all(|(a, _)| a.x >= 0.0 && a.x + a.w <= size.0 && a.y + a.h <= size.1));
        panel.click(row(1, PIN));
        assert!(matches!(inbox.try_recv(), Ok(Job::Pin(_))));
        panel.click(CLEAR);
        panel.click(FIELD);
        panel.click(CLEAR);
        assert!(inbox.try_recv().is_err());
        panel.click(CLEAR);
        assert!(matches!(inbox.try_recv(), Ok(Job::Clear)));
    }

    #[test]
    fn long_histories_load_in_pages() {
        let clips = (0..500).map(|k| clip(Kind::Text, &format!("salinan {k}"), k, false)).collect();
        let board = Arc::new(Mutex::new(Shared { clips: Arc::new(clips), ..Shared::default() }));
        let mut panel = ClipboardPanel::new(board, None, "");
        render(&mut panel, None);
        assert_eq!(panel.shown.len(), PAGE);
        panel.scroll(1e9);
        render(&mut panel, None);
        assert_eq!(panel.shown.len(), 2 * PAGE);
        assert!(panel.scroll > 0.0 && panel.scroll < panel.overflow);
        "salinan 499".chars().for_each(|c| panel.typed(c));
        assert_eq!(panel.shown, [499]);
    }
}
