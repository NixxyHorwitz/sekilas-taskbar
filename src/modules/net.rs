//! Kecepatan unduh dan unggah semua kartu jaringan.

use super::stats::Sampler;
use super::{Clicked, Detail, Element, MenuEntry, Module};
use crate::config::Config;
use crate::platform;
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
fn rate(bytes: f64, bits: bool) -> String {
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

impl Module for Net {
    fn id(&self) -> &'static str {
        "net"
    }

    fn name(&self) -> &'static str {
        "Internet"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let (down, up) = self.sampler.latest.lock().unwrap().net.unwrap_or_default();
        // "1,3 MB/s" cukup jadi "1,3M" di tampilan ringkas.
        let short = |bytes| rate(bytes, cfg.net.bits).replacen(' ', "", 1).chars().take_while(|c| !"Bb".contains(*c)).collect::<String>();
        if detail == Detail::Mini {
            let (top, bottom) = (short(down), short(up));
            return vec![Element::Info { glyph: None, top, bottom, widest: "88,8M", action: 0 }];
        }
        if detail == Detail::Compact {
            let (top, bottom) = (format!("↓ {}", short(down)), format!("↑ {}", short(up)));
            return vec![Element::Info { glyph: None, top, bottom, widest: "↓ 88,8M", action: 0 }];
        }
        vec![Element::Info {
            glyph: None,
            top: format!("↓ {}", rate(down, cfg.net.bits)),
            bottom: format!("↑ {}", rate(up, cfg.net.bits)),
            widest: "↓ 88,8 Mbps",
            action: 0,
        }]
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        platform::open("ms-settings:network-status", "");
        Clicked::Done
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![MenuEntry::new("", "Pakai satuan Mbps", 0, cfg.net.bits)]
    }

    fn menu_click(&mut self, _id: u32, cfg: &mut Config) {
        cfg.net.bits = !cfg.net.bits;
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
