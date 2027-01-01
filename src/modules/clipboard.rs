//! Tombol clipboard di taskbar. Yang merekam ada di `clips`.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose, glyph};
use crate::clips::{Board, Clip, Job, Kind, Recorder, shortcut};
use crate::config::{ClipboardConfig, Config, data_file};
use crate::platform;
use crate::popup::Panel;
use crate::popup::clipboard::ClipboardPanel;
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};

pub const ID: &str = "clipboard";
/// Folder riwayatnya, di sebelah exe.
pub const FOLDER: &str = "clipboard";
/// Nomor shortcut di `WM_HOTKEY`.
pub const PASTE_LAST: usize = 1;
pub const OPEN: usize = 2;

const RECORD: u32 = 1;
const SHOW_LAST: u32 = 2;
const BACKGROUND: u32 = 3;

const STYLES: &[Style] = &[TEXT_STYLES[0], TEXT_STYLES[1], TEXT_STYLES[2], ("besar", "Jumlah besar")];
const BLUE: u32 = 0x1A6DFF;

#[derive(Default)]
pub struct Clipboard {
    board: Board,
    /// Ada selama merekam.
    recorder: Option<Recorder>,
    days: u32,
    /// Shortcut yang sedang dipegang, termasuk yang gagal supaya tidak dicoba terus.
    held: [String; 2],
}

/// Nama file dari alamat lengkapnya.
pub fn file_name(path: &str) -> &str {
    path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path)
}

/// Satu baris ringkas tentang sebuah salinan.
pub fn summary(clip: &Clip) -> String {
    match clip.kind {
        Kind::Image => format!("Gambar {} × {}", clip.pixels.0, clip.pixels.1),
        Kind::Files => {
            let first = clip.text.lines().next().map_or("", file_name);
            if clip.size > 1 { format!("{first} +{}", clip.size - 1) } else { first.into() }
        }
        Kind::Text => clip.text.split_whitespace().take(24).collect::<Vec<_>>().join(" ").chars().take(120).collect(),
    }
}

impl Clipboard {
    pub fn records(cfg: &Config) -> bool {
        cfg.clipboard.record && (cfg.shows(ID) || cfg.clipboard.background)
    }

    fn switch(&mut self, on: bool, cfg: &ClipboardConfig) {
        let Some(main) = platform::main_window() else { return };
        if on {
            self.recorder = Some(Recorder::start(data_file(FOLDER), cfg.days, self.board.clone()));
            self.days = cfg.days;
            let _ = unsafe { AddClipboardFormatListener(main) };
        } else {
            let _ = unsafe { RemoveClipboardFormatListener(main) };
            self.recorder = None;
        }
    }

    /// Menyamakan shortcut dengan setelan. Isinya yang tidak bisa dipakai.
    fn hold(&mut self, cfg: &ClipboardConfig) -> Option<String> {
        let main = platform::main_window()?;
        let wanted = if self.recorder.is_some() { [cfg.paste_shortcut.clone(), cfg.open_shortcut.clone()] } else { Default::default() };
        if wanted == self.held {
            return None;
        }
        // Semua dilepas dulu, supaya dua shortcut bisa bertukar tempat.
        for id in [PASTE_LAST, OPEN] {
            let _ = unsafe { UnregisterHotKey(main, id as i32) };
        }
        let mut refused = Vec::new();
        for (text, id) in wanted.iter().zip([PASTE_LAST, OPEN]).filter(|(text, _)| !text.is_empty()) {
            let taken = |(modifiers, key)| unsafe { RegisterHotKey(main, id as i32, modifiers, key) }.is_ok();
            if !shortcut::parse(text).is_some_and(taken) {
                refused.push(text.clone());
            }
        }
        self.held = wanted;
        (!refused.is_empty()).then(|| refused.join(" dan "))
    }

    fn show(&self, style: &str, detail: Detail, last: bool) -> Vec<Element> {
        let clips = self.board.lock().unwrap().clips.clone();
        let count = clips.len().to_string();
        let caption = format!("{count} salinan");
        let text = clips.first().filter(|_| last).map(summary);
        let value = text.as_deref().unwrap_or("Clipboard");
        let glyph = glyph(ID);
        let button = Element::Icon { glyph, action: 0 };
        match (style, detail) {
            ("lencana", Detail::Compact | Detail::Mini) => vec![Element::Mark { mark: Mark::Badge { glyph, color: Some(BLUE) }, action: 0 }],
            ("kartu", Detail::Compact | Detail::Mini) => vec![Element::Back { tint: None }, button],
            ("besar", Detail::Mini) | ("ikon", Detail::Compact | Detail::Mini) => vec![button],
            ("besar", _) => compose(style, detail, Reading { glyph, color: None, value: &count, short: &count, widest: "000", caption: "Clipboard", action: 0 }),
            _ => compose(style, detail, Reading { glyph, color: Some(BLUE), value, short: value, widest: "", caption: &caption, action: 0 }),
        }
    }
}

impl Module for Clipboard {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Clipboard"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        self.show(self.style(cfg), detail, cfg.clipboard.show_last)
    }

    /// Cukup sebagai tombol, kecuali pengguna mau melihat isinya.
    fn resting(&self, cfg: &Config) -> bool {
        !cfg.clipboard.show_last
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if platform::is_settings() {
            return None;
        }
        let on = Self::records(cfg);
        if on != self.recorder.is_some() {
            self.switch(on, &cfg.clipboard);
        }
        if let Some(recorder) = self.recorder.as_ref().filter(|_| self.days != cfg.clipboard.days) {
            recorder.send(Job::Keep(cfg.clipboard.days));
            self.days = cfg.clipboard.days;
        }
        self.hold(&cfg.clipboard).map(|refused| Notice {
            title: format!("{refused} tidak bisa dipakai"),
            body: "Shortcut itu sudah dipakai aplikasi lain. Pilih yang lain di pengaturan Clipboard.".into(),
            silent: false,
        })
    }

    fn clips(&self) -> Option<&Recorder> {
        self.recorder.as_ref()
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Rekam yang disalin", RECORD, cfg.clipboard.record),
            MenuEntry::new("", "Tampilkan salinan terakhir", SHOW_LAST, cfg.clipboard.show_last),
            MenuEntry::new("", "Tetap merekam tanpa tombol", BACKGROUND, cfg.clipboard.background),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        let option = match id {
            RECORD => &mut cfg.clipboard.record,
            SHOW_LAST => &mut cfg.clipboard.show_last,
            _ => &mut cfg.clipboard.background,
        };
        *option = !*option;
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(ClipboardPanel::new(self.board.clone(), self.recorder.clone(), &cfg.clipboard.paste_shortcut)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_fit_one_line() {
        let clip = |kind, text: &str, size| Clip { hash: String::new(), kind, at: 0, text: text.into(), size, pixels: (1920, 1080), pinned: false, apart: false };
        assert_eq!(summary(&clip(Kind::Text, "  satu\r\n\tdua  ", 9)), "satu dua");
        assert_eq!(summary(&clip(Kind::Image, "", 9)), "Gambar 1920 × 1080");
        assert_eq!(summary(&clip(Kind::Files, "C:\\x\\a.txt\nC:\\b", 2)), "a.txt +1");
        assert_eq!(file_name("D:\\"), "D:");
        assert!(summary(&clip(Kind::Text, &"x".repeat(999), 999)).len() == 120);
    }

    #[test]
    fn it_records_only_when_asked() {
        let mut cfg = Config { modules: Vec::new(), ..Config::default() };
        assert!(!Clipboard::records(&cfg));
        cfg.toggle(ID);
        assert!(Clipboard::records(&cfg));
        cfg.clipboard.record = false;
        assert!(!Clipboard::records(&cfg));
        (cfg.clipboard, cfg.modules) = (ClipboardConfig { background: true, ..Default::default() }, Vec::new());
        assert!(Clipboard::records(&cfg));
    }
}
