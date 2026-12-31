//! Gabungan statistik: beberapa indikator dalam satu modul, dengan pop-up rincian.

use super::stats::{Kind, Sampler, Snapshot, readout};
use super::{Clicked, Cell, Detail, Element, Mark, MenuEntry, Module, Style, net};
use crate::config::{Config, FanSource, Look, STATS, SYSTEM, Shape};
use crate::marks::SAMPLES;
use crate::platform;
use crate::popup::Panel;
use crate::popup::system::SystemPanel;
use std::sync::Arc;

const HOVER: u32 = 100;
const TASK_MANAGER: u32 = 101;

const STYLES: &[Style] = &[
    ("tabel", "Tabel"),
    ("cincin", "Cincin bertumpuk"),
    ("kotak", "Kotak terisi"),
    ("grafik", "Grafik dan tabel"),
    ("tersibuk", "Tersibuk saja"),
];

/// Warna tetap tiap statistik, sama di taskbar dan di pop-up.
pub fn color(id: &str) -> u32 {
    match id {
        "cpu" => 0x4CB4FF,
        "ram" => 0xB08CFF,
        "gpu" => 0x5FCB73,
        "gpu_temp" => 0xFF8C52,
        "disk" => 0xFFC43D,
        "net" => 0x2ED3B7,
        "fan" => 0x9DB2CE,
        _ => 0x8FD14F,
    }
}

fn kind(id: &str) -> Option<Kind> {
    Some(match id {
        "cpu" => Kind::Cpu,
        "ram" => Kind::Ram,
        "gpu" => Kind::Gpu,
        "gpu_temp" => Kind::GpuTemp,
        "disk" => Kind::Disk,
        "battery" => Kind::Battery,
        _ => return None,
    })
}

/// Satu baris tabel dan seberapa penuh cincinnya. `None` kalau komputer ini tidak punya.
fn measure(id: &str, now: &Snapshot, cfg: &Config) -> Option<(Cell, f32)> {
    let cell = |label: &str, value: String, widest, heat| Cell { label: label.into(), value, widest, heat };
    match id {
        "net" => {
            let (down, _) = now.net.unwrap_or_default();
            // Skala akar supaya lalu lintas kecil tetap terlihat di cincin.
            Some((cell("Net", net::short(down, cfg.net.bits), "88,8M", 0.0), (down / 12_500_000.0).sqrt().min(1.0) as f32))
        }
        "fan" => {
            let rpm = now.fans.and_then(|f| f.rpm(FanSource::Fastest));
            let text = rpm.map_or("–".into(), super::fan::short);
            Some((cell("Kipas", text, "8,8k", 0.0), rpm.unwrap_or(0) as f32 / 6500.0))
        }
        _ => {
            let kind = kind(id)?;
            let r = readout(kind, now, cfg);
            if kind == Kind::Battery && r.value.is_none() && now.serial > 0 {
                return None;
            }
            let label = if kind == Kind::Battery { "Bat" } else { &r.label };
            let value = r.value.map_or("–".into(), |v| format!("{v:.0}{}", r.unit));
            Some((cell(label, value, "100%", r.heat), r.value.unwrap_or(0.0) / 100.0))
        }
    }
}

pub struct System {
    sampler: Arc<Sampler>,
}

impl System {
    pub fn new(sampler: Arc<Sampler>) -> Self {
        Self { sampler }
    }
}

impl Module for System {
    fn id(&self) -> &'static str {
        SYSTEM
    }

    fn name(&self) -> &'static str {
        "Sistem"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let now = self.sampler.latest.lock().unwrap().clone();
        let items: Vec<_> = cfg.system.items.iter().filter_map(|id| measure(id, &now, cfg).map(|(c, l)| (id.as_str(), c, l))).collect();
        if items.is_empty() {
            let text = if detail == Detail::Full { "Klik kanan, pilih isinya" } else { "" };
            return vec![Element::Info { glyph: Some('\u{E9D9}'), top: "Sistem".into(), bottom: text.into(), widest: "", action: 0 }];
        }
        let table = |count: usize| Element::Table { cells: items.iter().take(count).map(|i| i.1.clone()).collect(), action: 0 };
        let rings = Element::Mark {
            mark: Mark::Rings(items.iter().take(4).map(|(id, _, level)| ((level * 100.0).round() / 100.0, color(id))).collect()),
            action: 0,
        };
        let boxes = |count: usize| {
            items.iter().take(count).map(|(id, cell, level)| Element::Gauge {
                label: cell.label.clone(),
                value: cell.value.clone(),
                widest: "100%",
                level: *level,
                heat: cell.heat,
                history: Vec::new(),
                look: Look::new(Shape::Fill, &format!("#{:06X}", color(id)), true, false),
                tile: false,
                action: 0,
            })
        };
        let all = items.len();
        match (self.style(cfg), detail) {
            (_, Detail::Mini) => vec![rings],
            ("cincin", Detail::Full) => vec![rings, table(all)],
            ("cincin", Detail::Compact) => vec![rings, table(2)],
            ("kotak", Detail::Full) => boxes(all).collect(),
            ("kotak", Detail::Compact) => boxes(2).collect(),
            ("grafik", _) => {
                let id = items[0].0;
                let history = self.sampler.history(SAMPLES, |s| measure(id, s, cfg).map(|m| m.1));
                let graph = Element::Mark { mark: Mark::Graph { history, color: Some(color(id)) }, action: 0 };
                vec![graph, table(if detail == Detail::Full { all } else { 2 })]
            }
            ("tersibuk", _) => {
                // Yang dibandingkan hanya beban, bukan suhu atau sisa baterai.
                let busy = items.iter().filter(|i| matches!(i.0, "cpu" | "ram" | "gpu" | "disk")).max_by(|a, b| a.2.total_cmp(&b.2));
                let (_, cell, _) = busy.unwrap_or(&items[0]);
                let text = Element::Info { glyph: None, top: cell.value.clone(), bottom: cell.label.clone(), widest: "100%", action: 0 };
                if detail == Detail::Full { vec![rings, text] } else { vec![text] }
            }
            (_, Detail::Full) => vec![table(all)],
            (_, Detail::Compact) => vec![table(2)],
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(SystemPanel::new(self.sampler.clone(), None, cfg)))
    }

    fn popup_on_hover(&self, _action: u32, cfg: &Config) -> bool {
        cfg.system.open_on_hover
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let names = ["CPU", "RAM", "GPU", "Suhu GPU", "Disk", "Internet", "Kipas", "Baterai"];
        let mut items: Vec<_> = STATS
            .into_iter()
            .zip(names)
            .zip(0..)
            .map(|((id, name), at)| MenuEntry::new("Yang digabung", name, at, cfg.system.items.iter().any(|i| i == id)))
            .collect();
        items.push(MenuEntry::new("", "Buka rincian saat mouse diarahkan", HOVER, cfg.system.open_on_hover));
        items.push(MenuEntry::action("", '\u{E9D9}', "Task Manager", TASK_MANAGER));
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            HOVER => cfg.system.open_on_hover = !cfg.system.open_on_hover,
            TASK_MANAGER => platform::open("taskmgr.exe", ""),
            id => {
                let Some(stat) = STATS.get(id as usize) else { return };
                if cfg.system.items.iter().any(|i| i == stat) {
                    // Dikeluarkan dari sini berarti tidak dipakai, bukan muncul sendiri di taskbar.
                    cfg.put(stat, None);
                    cfg.modules.retain(|m| m != stat);
                } else {
                    cfg.put(stat, Some(SYSTEM));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_adds_and_removes_stats() {
        let mut cfg = Config { modules: vec![SYSTEM.into(), "cpu".into()], ..Config::default() };
        let mut system = System::new(Sampler::start(&Config { modules: Vec::new(), ..Config::default() }));
        system.menu_click(0, &mut cfg);
        system.menu_click(5, &mut cfg);
        assert_eq!(cfg.system.items, ["cpu", "net"]);
        system.menu_click(0, &mut cfg);
        assert!(!cfg.shows("cpu") && cfg.system.items == ["net"]);
    }
}
