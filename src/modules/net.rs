//! Kecepatan unduh dan unggah semua kartu jaringan.

use super::stats::Sampler;
use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Style};
use crate::config::Config;
use crate::marks::SAMPLES;
use crate::platform;
use crate::popup::Panel;
use crate::popup::system::SystemPanel;
use std::sync::Arc;

pub struct Net {
    sampler: Arc<Sampler>,
}

impl Net {
    pub fn new(sampler: Arc<Sampler>) -> Self {
        Self { sampler }
    }
}

/// Selalu tiga angka penting, supaya lebarnya stabil: "1,25 MB/s", "12,5 MB/s", "125 KB/s".
pub fn rate(bytes: f64, bits: bool) -> String {
    let (mut value, base, units) =
        if bits { (bytes * 8.0, 1000.0, ["Kbps", "Mbps", "Gbps"]) } else { (bytes, 1024.0, ["KB/s", "MB/s", "GB/s"]) };
    value /= base;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < units.len() {
        value /= base;
        unit += 1;
    }
    let decimals = if unit == 0 || value >= 99.95 { 0 } else { 1 };
    format!("{value:.decimals$} {}", units[unit]).replace('.', ",")
}

/// "1,3 MB/s" cukup jadi "1,3M" di tampilan sempit.
pub fn short(bytes: f64, bits: bool) -> String {
    rate(bytes, bits).replacen(' ', "", 1).chars().take_while(|c| !"Bb".contains(*c)).collect()
}

/// Seberapa tinggi kecepatan ini digambar, dibanding yang tercepat belakangan ini.
pub fn share(bytes: f64, peak: f64) -> f32 {
    // Di bawah 100 KB/s, lalu lintas latar tidak perlu terlihat seperti sedang mengunduh.
    ((bytes / peak.max(100.0 * 1024.0)) as f32 * 50.0).round() / 50.0
}

const STYLES: &[Style] =
    &[("biasa", "Dua baris"), ("grafik", "Grafik mulus"), ("meter", "Batang ganda"), ("kartu", "Kartu"), ("turun", "Unduhan saja")];
const MBPS: u32 = 0;
const OPEN_WINDOWS: u32 = 1;

impl Module for Net {
    fn id(&self) -> &'static str {
        "net"
    }

    fn name(&self) -> &'static str {
        "Internet"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let (down, up) = self.sampler.latest.lock().unwrap().net.unwrap_or_default();
        let bits = cfg.net.bits;
        let info = |top: String, bottom: String, widest| Element::Info { glyph: None, top, bottom, widest, action: 0 };
        let text = |detail| match detail {
            Detail::Full => info(format!("↓ {}", rate(down, bits)), format!("↑ {}", rate(up, bits)), "↓ 88,8 Mbps"),
            Detail::Compact => info(format!("↓ {}", short(down, bits)), format!("↑ {}", short(up, bits)), "↓ 88,8M"),
            Detail::Mini => info(short(down, bits), short(up, bits), "88,8M"),
        };
        let recent = self.sampler.history(SAMPLES, |s| s.net);
        let peak = recent.iter().map(|n| n.0.max(n.1)).fold(0.0, f64::max);
        let meter = || Element::Mark { mark: Mark::Meter([share(down, peak), share(up, peak)]), action: 0 };
        match (self.style(cfg), detail) {
            ("grafik", Detail::Full | Detail::Compact) => {
                let history = recent.iter().map(|n| share(n.0, peak)).collect();
                let graph = Element::Mark { mark: Mark::Graph { history, color: Some(super::system::color("net")) }, action: 0 };
                vec![graph, text(detail)]
            }
            ("meter", Detail::Mini) => vec![meter()],
            ("meter", _) => vec![meter(), text(detail)],
            ("kartu", _) => vec![Element::Back { tint: None }, text(detail)],
            ("turun", Detail::Full) => vec![Element::Info { glyph: Some('\u{E896}'), top: rate(down, bits), bottom: String::new(), widest: "88,8 Mbps", action: 0 }],
            ("turun", Detail::Compact) => vec![info(format!("↓ {}", short(down, bits)), String::new(), "↓ 88,8M")],
            ("turun", Detail::Mini) => vec![info(short(down, bits), String::new(), "88,8M")],
            _ => vec![text(detail)],
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(SystemPanel::new(self.sampler.clone(), Some("net"), cfg)))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Pakai satuan Mbps", MBPS, cfg.net.bits),
            MenuEntry::action("", '\u{E774}', "Setelan jaringan Windows", OPEN_WINDOWS),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            MBPS => cfg.net.bits = !cfg.net.bits,
            _ => platform::open("ms-settings:network-status", ""),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_stay_short() {
        assert_eq!(rate(0.0, false), "0 KB/s");
        assert_eq!(rate(80.0 * 1024.0, false), "80 KB/s");
        assert_eq!(rate(1.26 * 1024.0 * 1024.0, false), "1,3 MB/s");
        assert_eq!(rate(1_250_000.0, true), "10,0 Mbps");
        assert_eq!(rate(1000.0 * 1024.0, false), "1,0 MB/s");
        for power in 0..32 {
            assert!(rate(1.7f64.powi(power), power % 2 == 0).chars().count() <= 9);
        }
    }
}
