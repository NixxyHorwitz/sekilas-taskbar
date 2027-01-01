//! Tombol cepat: tangkapan layar, kunci laptop, tampilkan desktop, dan pintasan pengguna.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Style};
use crate::config::{ActionsConfig, Config};
use crate::platform;
use crate::popup::Panel;
use crate::popup::actions::ActionsPanel;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND};

/// Id, nama, ikon, dan warna lencananya.
pub const ACTIONS: [(&str, &str, char, u32); 10] = [
    ("screenshot", "Tangkap layar", '\u{E7A8}', 0x3B82F6),
    ("desktop", "Desktop", '\u{E8FC}', 0x14A38B),
    ("lock", "Kunci laptop", '\u{E72E}', 0xE5603D),
    ("tasks", "Semua jendela", '\u{E7C4}', 0x7C5CFC),
    ("explorer", "File Explorer", '\u{E8B7}', 0xD99A1C),
    ("calculator", "Kalkulator", '\u{E8EF}', 0x4B6B94),
    ("notepad", "Notepad", '\u{E70B}', 0x2F9E57),
    ("screen_off", "Matikan layar", '\u{E7F4}', 0x59616E),
    ("trash", "Recycle Bin", '\u{E74D}', 0x8A5A44),
    ("settings", "Setelan Windows", '\u{E713}', 0x5B6472),
];
/// Pintasan pengguna.
const LINK: (char, u32) = ('\u{E71B}', 0xC2487F);
const MORE: u32 = 900;

const STYLES: &[Style] = &[("ikon", "Ikon"), ("lencana", "Lencana warna"), ("kartu", "Kartu"), ("folder", "Satu tombol")];

/// Kunci, nama, dan warna bawaan semua lencana.
pub fn colors() -> [(&'static str, &'static str, u32); ACTIONS.len() + 1] {
    std::array::from_fn(|k| ACTIONS.get(k).map_or(("tautan", "Pintasan sendiri", LINK.1), |a| (a.0, a.1, a.3)))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub glyph: char,
    pub color: u32,
}

/// Yang dipilih pengguna, berurutan. Nomornya dipakai sebagai aksi.
pub fn chosen(cfg: &ActionsConfig) -> Vec<Shortcut> {
    let known = cfg.items.iter().filter_map(|id| ACTIONS.iter().find(|a| a.0 == id));
    let own = known.map(|&(_, name, glyph, color)| Shortcut { name: name.into(), glyph, color });
    let links = cfg.links.iter().map(|link| Shortcut { name: link.name.clone(), glyph: LINK.0, color: LINK.1 });
    own.chain(links).collect()
}

pub fn run(cfg: &ActionsConfig, index: usize) {
    let known: Vec<_> = cfg.items.iter().filter(|id| ACTIONS.iter().any(|a| a.0 == *id)).collect();
    let Some(id) = known.get(index) else {
        if let Some(link) = cfg.links.get(index - known.len()) {
            platform::open(link.target.trim(), "");
        }
        return;
    };
    match id.as_str() {
        "screenshot" => platform::open("ms-screenclip:", ""),
        "desktop" => platform::open("explorer.exe", "shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}"),
        "tasks" => platform::open("explorer.exe", "shell:::{3080F90E-D7AD-11D9-BD98-0000947B0257}"),
        "explorer" => platform::open("explorer.exe", ""),
        "calculator" => platform::open("calc.exe", ""),
        "notepad" => platform::open("notepad.exe", ""),
        "trash" => platform::open("explorer.exe", "shell:RecycleBinFolder"),
        "settings" => platform::open("ms-settings:", ""),
        "lock" => {
            let _ = unsafe { LockWorkStation() };
        }
        // Angka 2 berarti mati. Mouse atau keyboard menyalakannya lagi.
        _ => {
            let _ = unsafe { PostMessageW(HWND_BROADCAST, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2)) };
        }
    }
}

pub struct Actions;

impl Module for Actions {
    fn id(&self) -> &'static str {
        "actions"
    }

    fn name(&self) -> &'static str {
        "Tombol cepat"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let all = chosen(&cfg.actions);
        let style = self.style(cfg);
        let more = |glyph| Element::Mark { mark: Mark::Badge { glyph, color: None }, action: MORE };
        if style == "folder" || detail == Detail::Mini || all.is_empty() {
            let text = |top: &str, bottom: String| Element::Info { glyph: None, top: top.into(), bottom, widest: "", action: MORE };
            return match detail {
                Detail::Full => vec![more('\u{E945}'), text("Tombol cepat", format!("{} tombol", all.len()))],
                Detail::Compact => vec![more('\u{E945}'), text("Cepat", String::new())],
                Detail::Mini => vec![more('\u{E945}')],
            };
        }
        // Yang tidak muat tetap bisa dibuka dari tombol terakhir.
        let most = if detail == Detail::Full { 8 } else { 2 };
        let mut elements: Vec<_> = all
            .iter()
            .take(most)
            .zip(0..)
            .map(|(s, action)| match style {
                "lencana" => Element::Mark { mark: Mark::Badge { glyph: s.glyph, color: Some(s.color) }, action },
                _ => Element::Icon { glyph: s.glyph, action },
            })
            .collect();
        if all.len() > most {
            elements.push(Element::Button { glyph: '\u{E712}', on: true, action: MORE });
        }
        if style == "kartu" {
            elements.insert(0, Element::Back { tint: None });
        }
        elements
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn click(&mut self, action: u32, cfg: &Config) -> Clicked {
        if action >= MORE {
            return Clicked::OpenPopup;
        }
        run(&cfg.actions, action as usize);
        Clicked::Done
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(ActionsPanel::new(cfg.actions.clone())))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let on = |id: &str| cfg.actions.items.iter().any(|i| i == id);
        ACTIONS.iter().zip(0..).map(|(a, at)| MenuEntry::new("Tombol", a.1, at, on(a.0))).collect()
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        toggle(&mut cfg.actions, id as usize);
    }
}

pub fn toggle(cfg: &mut ActionsConfig, index: usize) {
    let Some((id, ..)) = ACTIONS.get(index) else { return };
    if cfg.items.iter().any(|i| i == id) {
        cfg.items.retain(|i| i != id);
    } else {
        cfg.items.push(id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Link;

    #[test]
    fn unknown_ids_are_ignored_and_links_come_last() {
        let mut cfg = ActionsConfig { items: vec!["lock".into(), "entah".into()], links: vec![Link { name: "Kerja".into(), target: "D:\\".into() }] };
        assert_eq!(chosen(&cfg).iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Kunci laptop", "Kerja"]);
        toggle(&mut cfg, 2);
        toggle(&mut cfg, 0);
        assert_eq!(cfg.items, ["entah", "screenshot"]);
    }
}
