//! Kotak ketik satu baris.

use super::{Key, Painter};
use crate::canvas::Area;
use crate::platform;
use crate::render::Face;
use windows::Win32::Graphics::Gdi::DT_LEFT;

const LIMIT: usize = 500;

#[derive(Default)]
pub struct Input {
    pub text: String,
    /// Letak kursor dalam byte, selalu di batas karakter.
    caret: usize,
    /// Semua teks sedang terpilih (Ctrl+A).
    pub all: bool,
}

impl Input {
    pub fn set(&mut self, text: &str) {
        *self = Self { text: text.into(), caret: text.len(), all: false };
    }

    pub fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    fn previous(&self) -> usize {
        self.text[..self.caret].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.text[self.caret..].chars().next().map_or(self.caret, |c| self.caret + c.len_utf8())
    }

    fn insert(&mut self, text: &str) {
        if self.all {
            self.set("");
        }
        let room = LIMIT.saturating_sub(self.text.chars().count());
        // Baris baru dari teks yang ditempel menjadi spasi.
        let clean: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(room).collect();
        self.text.insert_str(self.caret, &clean);
        self.caret += clean.len();
    }

    pub fn typed(&mut self, character: char) {
        match character {
            '\u{8}' if self.all => self.set(""),
            '\u{8}' => {
                let from = self.previous();
                self.text.replace_range(from..self.caret, "");
                self.caret = from;
            }
            // Ctrl+Backspace menghapus satu kata.
            '\u{7F}' => {
                let head = self.text[..self.caret].trim_end();
                let from = head.rfind(' ').map_or(0, |i| i + 1);
                self.text.replace_range(from..self.caret, "");
                self.caret = from;
            }
            '\u{1}' => self.all = !self.text.is_empty(),
            '\u{3}' if self.all => platform::set_clipboard(&self.text),
            '\u{16}' => self.insert(platform::clipboard().unwrap_or_default().trim()),
            c if !c.is_control() => self.insert(c.encode_utf8(&mut [0; 4])),
            _ => {}
        }
    }

    pub fn key(&mut self, key: Key) {
        match key {
            Key::Delete if self.all => self.set(""),
            Key::Delete => {
                let to = self.next();
                self.text.replace_range(self.caret..to, "");
            }
            Key::Left => self.caret = if self.all { 0 } else { self.previous() },
            Key::Right => self.caret = if self.all { self.text.len() } else { self.next() },
            Key::Home => self.caret = 0,
            Key::End => self.caret = self.text.len(),
            Key::Enter | Key::Up | Key::Down => return,
        }
        self.all = false;
    }

    /// Bagian teks yang muat di `width` dengan kursor tetap terlihat, dan letak kursornya.
    pub fn visible(&self, width: f32, measure: impl Fn(&str) -> f32) -> (&str, f32) {
        let mut from = 0;
        while measure(&self.text[from..self.caret]) > width {
            from += self.text[from..].chars().next().map_or(1, char::len_utf8);
        }
        (&self.text[from..], measure(&self.text[from..self.caret]))
    }

    /// Menggambar teks, pilihan, dan kursornya di dalam `a`.
    pub fn paint(&self, p: &mut Painter, a: Area, size: f32, hint: &str, caret_on: bool) {
        let (theme, accent) = (p.theme, p.accent());
        let measure = |s: &str| theme.measure(Face::Text, size, s);
        let (visible, caret) = self.visible(a.w, measure);
        let middle = a.y + a.h / 2.0;
        if self.text.is_empty() {
            p.text((Face::Text, size), hint, a, theme.ink(0x68), DT_LEFT);
        } else {
            if self.all {
                let mark = Area::new(a.x, middle - p.px(8.5), measure(visible).min(a.w), p.px(17.0));
                p.canvas.fill(mark, p.px(2.0), accent & 0x60FF_FFFF);
            }
            p.canvas.text(theme.font(Face::Text, size), visible, a, theme.ink(0xFF), DT_LEFT);
        }
        if caret_on {
            let line = Area::new((a.x + caret).round(), (middle - p.px(7.5)).round(), p.px(1.5).round().max(1.0), p.px(15.0));
            p.canvas.fill(line, 0.0, accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Input {
        let mut input = Input::default();
        text.chars().for_each(|c| input.typed(c));
        input
    }

    #[test]
    fn editing_respects_character_boundaries() {
        let mut input = typed("kopi ☕🙂");
        input.typed('\u{8}');
        assert_eq!(input.text, "kopi ☕");
        input.key(Key::Left);
        input.typed('!');
        assert_eq!(input.text, "kopi !☕");
        input.key(Key::Delete);
        assert_eq!(input.text, "kopi !");
        input.key(Key::Home);
        input.key(Key::Left);
        input.typed('\u{8}');
        input.key(Key::Right);
        input.typed('-');
        assert_eq!(input.text, "k-opi !");
    }

    #[test]
    fn word_delete_select_all_and_limit() {
        let mut input = typed("beli susu cokelat");
        input.typed('\u{7F}');
        assert_eq!(input.text, "beli susu ");
        input.typed('\u{1}');
        input.typed('x');
        assert_eq!(input.text, "x");
        input.insert(&"a\nb".repeat(400));
        assert_eq!(input.text.chars().count(), LIMIT);
        assert!(!input.text.contains('\n'));
    }

    #[test]
    fn long_text_scrolls_to_keep_the_caret_visible() {
        let input = typed("abcdefghij");
        let measure = |s: &str| s.len() as f32;
        assert_eq!(input.visible(4.0, measure), ("ghij", 4.0));
        assert_eq!(input.visible(50.0, measure), ("abcdefghij", 10.0));
    }
}
