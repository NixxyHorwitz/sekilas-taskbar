//! Modul Pintar: satu tempat di taskbar yang isinya berganti ke modul yang sedang penting.
//!
//! Setiap modul menilai sendiri seberapa penting isinya lewat [`Module::rank`]. Yang tertinggi
//! ditampilkan persis seperti aslinya, dan kliknya diteruskan ke modul itu.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Style, glyph, view as view_of};
use crate::config::Config;
use crate::platform;
use std::time::{Duration, Instant};

pub const ID: &str = "smart";
/// Dipakai kalau tidak ada yang perlu ditampilkan.
const QUIET: &str = "calendar";
/// Mulai nilai ini, isinya boleh langsung menggantikan yang sedang tampil.
pub const URGENT: u8 = 70;
/// Paling sebentar tiap isi tampil, supaya tidak berkedip-kedip.
const DWELL: Duration = Duration::from_secs(5);

const SKIP: u32 = 1;
const SETTINGS: u32 = 2;

const STYLES: &[Style] = &[("asli", "Seperti modulnya"), ("kartu", "Dalam kartu"), ("lencana", "Dengan lencana"), ("ringkas", "Selalu ringkas")];

#[derive(Default)]
pub struct Smart {
    /// Yang bisa ditampilkan sekarang, dari yang paling penting.
    ranks: Vec<(&'static str, u8)>,
    now: Option<&'static str>,
    since: Option<Instant>,
    /// Dipilih pengguna dengan menggulir, sampai waktu ini.
    held: Option<Instant>,
}

/// Menilai semua modul yang ikut dijaga, lalu menyerahkannya ke Modul Pintar.
pub fn weigh(modules: &mut [Box<dyn Module>], cfg: &Config) {
    let Some(smart) = modules.iter().position(|m| m.id() == ID).filter(|_| cfg.shows(ID)) else { return };
    let mut ranks: Vec<(&'static str, u8)> = modules
        .iter()
        .filter(|m| cfg.runs(m.id()) && !(cfg.smart.skip_visible && cfg.on_bar(m.id())))
        .map(|m| (m.id(), m.rank(cfg)))
        .filter(|r| r.1 > 0)
        .collect();
    ranks.sort_by_key(|r| std::cmp::Reverse(r.1));
    modules[smart].consider(ranks, Instant::now());
}

/// Modul yang sedang diwakili `index`: dirinya sendiri, kecuali untuk Modul Pintar.
pub fn owner(modules: &[Box<dyn Module>], index: usize) -> usize {
    match modules[index].stands_for() {
        Some(id) => modules.iter().position(|m| m.id() == id).unwrap_or(index),
        None => index,
    }
}

pub fn view(modules: &[Box<dyn Module>], index: usize, cfg: &Config, detail: Detail) -> Vec<Element> {
    let shown = owner(modules, index);
    if shown == index {
        return Vec::new();
    }
    let style = modules[index].style(cfg);
    let detail = match (style, detail) {
        ("ringkas", Detail::Full) => Detail::Compact,
        ("ringkas", _) => Detail::Mini,
        _ => detail,
    };
    let mut elements = view_of(modules, shown, cfg, detail);
    // Tampilan ringkas sebagian modul memang kosong, misalnya yang sedang tidak punya isi.
    if elements.is_empty() {
        return elements;
    }
    match style {
        "kartu" => match &mut elements[0] {
            // Sampulnya digambar bersama kartunya sendiri.
            Element::Song { card, .. } => *card = true,
            Element::Back { .. } => {}
            _ => elements.insert(0, Element::Back { tint: None }),
        },
        "lencana" => {
            let badge = Element::Mark { mark: Mark::Badge { glyph: glyph(modules[shown].id()), color: None }, action: 0 };
            let (plain, pictures): (Vec<_>, Vec<_>) = elements.into_iter().partition(|e| matches!(e, Element::Info { .. } | Element::Big { .. }));
            // Lagu, cuaca, dan timer sudah punya gambarnya sendiri.
            if pictures.iter().any(|e| !matches!(e, Element::Mark { .. } | Element::Back { .. } | Element::Icon { .. })) {
                return view_of(modules, shown, cfg, detail);
            }
            elements = plain;
            if detail == Detail::Mini || elements.is_empty() {
                return vec![badge];
            }
            for element in &mut elements {
                if let Element::Info { glyph, .. } = element {
                    *glyph = None;
                }
            }
            elements.insert(0, badge);
        }
        _ => {}
    }
    elements
}

impl Smart {
    fn show(&mut self, id: &'static str, now: Instant) {
        if self.now != Some(id) {
            (self.now, self.since) = (Some(id), Some(now));
        }
    }

    fn rank_of(&self, id: &str) -> Option<u8> {
        self.ranks.iter().find(|r| r.0 == id).map(|r| r.1)
    }
}

impl Module for Smart {
    fn id(&self) -> &'static str {
        ID
    }

    fn name(&self) -> &'static str {
        "Modul Pintar"
    }

    fn view(&self, _cfg: &Config, _detail: Detail) -> Vec<Element> {
        Vec::new()
    }

    fn example(&self, _cfg: &Config, detail: Detail) -> Vec<Element> {
        match detail {
            Detail::Full => vec![Element::Info { glyph: Some(glyph(ID)), top: "Modul Pintar".into(), bottom: "Yang penting saja".into(), widest: "", action: 0 }],
            _ => vec![Element::Icon { glyph: glyph(ID), action: 0 }],
        }
    }

    fn stands_for(&self) -> Option<&'static str> {
        Some(self.now.unwrap_or(QUIET))
    }

    fn consider(&mut self, ranks: Vec<(&'static str, u8)>, now: Instant) {
        self.ranks = ranks;
        let Some(&(best, rank)) = self.ranks.first() else {
            (self.now, self.since, self.held) = (None, None, None);
            return;
        };
        let current = self.now.and_then(|id| self.rank_of(id));
        // Pilihan pengguna dihormati, kecuali ada yang mendesak.
        if self.held.is_some_and(|until| now < until) && current.is_some_and(|c| rank < URGENT || rank <= c) {
            return;
        }
        self.held = None;
        let settled = self.since.is_none_or(|since| now.duration_since(since) >= DWELL);
        match current {
            Some(current) if rank <= current || !settled && rank < URGENT => {}
            _ => self.show(best, now),
        }
    }

    fn scroll(&mut self, steps: i32, cfg: &Config) -> bool {
        if self.ranks.len() < 2 {
            return false;
        }
        let at = self.now.and_then(|id| self.ranks.iter().position(|r| r.0 == id)).unwrap_or(0) as i32;
        let next = (at - steps.signum()).rem_euclid(self.ranks.len() as i32) as usize;
        let now = Instant::now();
        self.show(self.ranks[next].0, now);
        self.held = Some(now + Duration::from_secs(cfg.smart.hold.into()));
        true
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::Done
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Lewati yang sudah tampil", SKIP, cfg.smart.skip_visible),
            MenuEntry::action("", '\u{E713}', "Pilih yang dijaga…", SETTINGS),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            SKIP => cfg.smart.skip_visible = !cfg.smart.skip_visible,
            _ => platform::open_settings(ID),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::all;

    #[test]
    fn urgent_things_come_first_and_calm_ones_wait() {
        let (mut smart, start) = (Smart::default(), Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(smart.stands_for(), Some(QUIET));
        smart.consider(vec![("weather", 10)], at(0));
        assert_eq!(smart.now, Some("weather"));
        // Lagu menunggu giliran, baterai lemah tidak.
        smart.consider(vec![("media", 40), ("weather", 10)], at(1));
        assert_eq!(smart.now, Some("weather"));
        smart.consider(vec![("media", 40), ("weather", 10)], at(6));
        assert_eq!(smart.now, Some("media"));
        smart.consider(vec![("battery", 90), ("media", 40)], at(7));
        assert_eq!(smart.now, Some("battery"));
        smart.consider(vec![("media", 40)], at(8));
        assert_eq!(smart.now, Some("media"));
        // Nilai yang sama tidak saling berebut.
        smart.consider(vec![("todo", 40), ("media", 40)], at(60));
        assert_eq!(smart.now, Some("media"));
        smart.consider(Vec::new(), at(61));
        assert_eq!(smart.stands_for(), Some(QUIET));
    }

    #[test]
    fn scrolling_picks_by_hand_for_a_while() {
        let (mut smart, cfg, start) = (Smart::default(), Config::default(), Instant::now());
        let ranks = || vec![("media", 40), ("todo", 14), ("weather", 10)];
        smart.consider(ranks(), start);
        assert!(smart.scroll(-1, &cfg));
        assert_eq!(smart.now, Some("todo"));
        smart.consider(ranks(), start + Duration::from_secs(8));
        assert_eq!(smart.now, Some("todo"));
        smart.consider([vec![("quake", 95)], ranks()].concat(), start + Duration::from_secs(9));
        assert_eq!(smart.now, Some("quake"));
        (smart.now, smart.held) = (Some("todo"), Some(start + Duration::from_secs(20)));
        smart.consider(ranks(), start + Duration::from_secs(40));
        assert_eq!(smart.now, Some("media"));
        smart.scroll(1, &cfg);
        assert_eq!(smart.now, Some("weather"));
    }

    #[test]
    fn it_looks_like_the_module_it_stands_for() {
        let mut cfg = Config { modules: vec![ID.into()], ..Config::default() };
        cfg.smart.watch = vec!["stopwatch".into()];
        let mut modules = all(&cfg);
        let index = modules.iter().position(|m| m.id() == ID).unwrap();
        weigh(&mut modules, &cfg);
        // Tanpa apa-apa yang penting, tanggal yang tampil.
        let quiet = modules.iter().position(|m| m.id() == QUIET).unwrap();
        assert_eq!(view_of(&modules, index, &cfg, Detail::Full), view_of(&modules, quiet, &cfg, Detail::Full));
        let stopwatch = modules.iter().position(|m| m.id() == "stopwatch").unwrap();
        modules[stopwatch].click(0, &cfg);
        weigh(&mut modules, &cfg);
        assert_eq!(owner(&modules, index), stopwatch);
        for (style, _) in STYLES {
            cfg.styles.insert(ID.into(), (*style).into());
            assert!(!view_of(&modules, index, &cfg, Detail::Full).is_empty(), "{style}");
        }
        // Yang sudah tampil sendiri dilewati, kecuali diminta.
        cfg.toggle("stopwatch");
        weigh(&mut modules, &cfg);
        assert_eq!(owner(&modules, index), quiet);
        cfg.smart.skip_visible = false;
        weigh(&mut modules, &cfg);
        assert_eq!(owner(&modules, index), stopwatch);
    }
}
