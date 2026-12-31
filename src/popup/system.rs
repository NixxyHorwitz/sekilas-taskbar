//! Rincian statistik sistem: grafik, beban per inti, memori GPU, drive, dan proses teratas.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::{Config, FanSource, SYSTEM};
use crate::modules::details::{Details, Process, size, span};
use crate::modules::fan::{FULL_SPEED, thousands};
use crate::modules::net::rate;
use crate::modules::stats::{Sampler, Snapshot, TRAIL};
use crate::modules::system::color;
use crate::modules::{Module, glyph};
use crate::platform;
use crate::render::{Face, Theme};
use std::sync::Arc;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const PAD: f32 = 12.0;
const CARD: f32 = 218.0;
const GAP: f32 = 8.0;
const HEADER: f32 = 42.0;
/// Jarak isi ke tepi kartunya.
const INSET: f32 = 10.0;
const TITLE: f32 = 26.0;
const GRAPH: f32 = 44.0;
const LINE: f32 = 18.0;
const TOP: usize = 6;

const TASK_MANAGER: u32 = 1;
const BY_CPU: u32 = 2;
const BY_MEMORY: u32 = 3;
const EDIT: u32 = 4;
/// Aksi di atas ini berarti kartu milik modul dengan indeks `aksi - MODULE`.
const MODULE: u32 = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Card {
    Cpu,
    Ram,
    Gpu,
    Disk,
    Net,
    Battery,
    Fan,
    Processes,
}

impl Card {
    /// Modul yang diwakili kartu ini.
    fn id(self) -> &'static str {
        match self {
            Self::Cpu | Self::Processes => "cpu",
            Self::Ram => "ram",
            Self::Gpu => "gpu",
            Self::Disk => "disk",
            Self::Net => "net",
            Self::Battery => "battery",
            Self::Fan => "fan",
        }
    }

    fn of(id: &str) -> Self {
        match id {
            "cpu" => Self::Cpu,
            "ram" => Self::Ram,
            "gpu" | "gpu_temp" => Self::Gpu,
            "disk" => Self::Disk,
            "net" => Self::Net,
            "battery" => Self::Battery,
            _ => Self::Fan,
        }
    }
}

pub struct SystemPanel {
    sampler: Arc<Sampler>,
    /// Hanya satu statistik, atau semua isi gabungan.
    only: Option<&'static str>,
    cards: Vec<Card>,
    bits: bool,
    gpu: String,
    now: Arc<Snapshot>,
    details: Option<Arc<Details>>,
    by_memory: bool,
    /// Indeks modul tiap kartu, untuk menu klik kanan.
    modules: Vec<Option<usize>>,
}

/// Urutan proses, yang terberat di depan.
fn heaviest(processes: &[Process], by_memory: bool) -> Vec<&Process> {
    let mut sorted: Vec<_> = processes.iter().collect();
    if by_memory {
        sorted.sort_by(|a, b| b.memory.cmp(&a.memory));
    } else {
        sorted.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
    }
    sorted.truncate(TOP);
    sorted
}

/// Membagi kartu ke dua kolom: tiap kartu masuk ke kolom yang sedang lebih pendek.
fn columns(heights: &[f32]) -> (Vec<(usize, f32)>, f32) {
    let count = if heights.len() > 2 { 2 } else { 1 };
    let mut filled = vec![0.0f32; count];
    let mut places = Vec::with_capacity(heights.len());
    for height in heights {
        let shortest = (0..count).min_by(|&a, &b| filled[a].total_cmp(&filled[b])).unwrap_or(0);
        places.push((shortest, filled[shortest]));
        filled[shortest] += height + GAP;
    }
    (places, filled.into_iter().fold(0.0, f32::max) - GAP)
}

impl SystemPanel {
    pub fn new(sampler: Arc<Sampler>, only: Option<&'static str>, cfg: &Config) -> Self {
        sampler.watch();
        let now = sampler.latest.lock().unwrap().clone();
        let mut panel = Self {
            sampler,
            only,
            cards: Vec::new(),
            bits: false,
            gpu: String::new(),
            now,
            details: None,
            by_memory: only == Some("ram"),
            modules: Vec::new(),
        };
        panel.configure(cfg);
        panel
    }

    fn configure(&mut self, cfg: &Config) {
        let items: Vec<&str> = match self.only {
            Some(id) => vec![id],
            None => cfg.system.items.iter().map(String::as_str).collect(),
        };
        self.cards.clear();
        for card in items.into_iter().map(Card::of) {
            if !self.cards.contains(&card) {
                self.cards.push(card);
            }
        }
        if self.cards.iter().any(|c| matches!(c, Card::Cpu | Card::Ram)) {
            self.cards.push(Card::Processes);
        }
        (self.bits, self.gpu) = (cfg.net.bits, cfg.gpu.clone());
    }

    fn height(&self, card: Card) -> f32 {
        let details = self.details.as_deref();
        TITLE + INSET + match card {
            Card::Cpu => GRAPH + 6.0 + 24.0 + LINE,
            Card::Ram => GRAPH + LINE + 4.0,
            Card::Gpu => GRAPH + 4.0 + self.now.gpus.len().max(1) as f32 * 33.0,
            Card::Disk => details.map_or(1, |d| d.drives.len().max(1)) as f32 * 30.0 + LINE,
            Card::Net => GRAPH + LINE + 4.0,
            Card::Battery => 14.0 + LINE,
            Card::Fan => 2.0 * 24.0,
            Card::Processes => TOP as f32 * LINE + 2.0,
        }
    }

    fn places(&self) -> (Vec<(usize, f32)>, f32) {
        columns(&self.cards.iter().map(|c| self.height(*c)).collect::<Vec<_>>())
    }

    fn history(&self, field: impl Fn(&Snapshot) -> Option<f32>) -> Vec<f32> {
        self.sampler.history(TRAIL, field)
    }

    fn paint_card(&self, p: &mut Painter, a: Area, card: Card) {
        let theme = p.theme;
        let inside = Area::new(a.x + p.px(INSET), a.y + p.px(5.0), a.w - p.px(2.0 * INSET), p.px(TITLE - 5.0));
        let body = Area { y: a.y + p.px(TITLE + 2.0), ..inside };
        let tint = 0xFF00_0000 | color(card.id());
        let title = |p: &mut Painter, name: &str, value: &str| {
            p.icon(glyph(card.id()), 12.0, Area { w: p.px(14.0), ..inside }, tint);
            p.text((Face::Strong, 12.5), name, Area { x: inside.x + p.px(20.0), ..inside }, theme.ink(0xF0), DT_LEFT);
            p.text((Face::Strong, 14.0), value, inside, theme.ink(0xFF), DT_RIGHT);
        };
        let percent = |v: Option<f32>| v.map_or("–".into(), |v| format!("{v:.0}%"));
        let graph = Area { h: p.px(GRAPH), ..body };
        let under = |p: &Painter, y: f32| Area { y: body.y + p.px(y), h: p.px(LINE), ..body };
        let faint = theme.ink(0xA0);
        let details = self.details.as_deref();
        match card {
            Card::Cpu => {
                title(p, "Prosesor", &percent(self.now.cpu));
                theme.curve(p.canvas, graph, &self.history(|s| s.cpu.map(|v| v / 100.0)), TRAIL, tint);
                let cores = details.map_or(&[][..], |d| &d.cores);
                let strip = Area { y: graph.y + graph.h + p.px(6.0), h: p.px(20.0), ..body };
                let step = strip.w / cores.len().max(1) as f32;
                let gap = if step > p.px(5.0) { p.px(2.0) } else { p.px(1.0) };
                for (load, k) in cores.iter().zip(0..) {
                    let bar = Area::new(strip.x + step * k as f32, strip.y, step - gap, strip.h);
                    p.canvas.fill(bar, p.px(1.5), theme.ink(0x18));
                    let tall = (bar.h * load).max(1.0);
                    p.canvas.fill(Area { y: bar.y + bar.h - tall, h: tall, ..bar }, p.px(1.5), tint);
                }
                let row = under(p, GRAPH + 6.0 + 24.0);
                if let Some(d) = details {
                    let speed = d.ghz.map_or(String::new(), |g| format!("{g:.2} GHz").replace('.', ","));
                    p.text((Face::Text, 11.5), &speed, row, faint, DT_LEFT);
                    let count: u32 = d.processes.iter().map(|p| p.count).sum();
                    p.text((Face::Text, 11.5), &format!("{count} proses · {} thread", thousands(d.threads)), row, faint, DT_RIGHT);
                }
            }
            Card::Ram => {
                title(p, "Memori", &percent(self.now.ram));
                theme.curve(p.canvas, graph, &self.history(|s| s.ram.map(|v| v / 100.0)), TRAIL, tint);
                if let Some(d) = details {
                    let row = under(p, GRAPH + 4.0);
                    p.text((Face::Text, 11.5), &format!("{} dari {}", size(d.memory.0), size(d.memory.1)), row, faint, DT_LEFT);
                    p.text((Face::Text, 11.5), &format!("sisa {}", size(d.memory.1 - d.memory.0)), row, faint, DT_RIGHT);
                }
            }
            Card::Gpu => {
                let load = |s: &Snapshot| crate::modules::stats::pick(&s.gpus, &self.gpu, |g| Some(g.load));
                title(p, "GPU", &percent(load(&self.now)));
                theme.curve(p.canvas, graph, &self.history(|s| load(s).map(|v| v / 100.0)), TRAIL, tint);
                for (gpu, k) in self.now.gpus.iter().zip(0..) {
                    let row = under(p, GRAPH + 5.0 + 33.0 * k as f32);
                    let side = p.px(74.0);
                    let heat = gpu.celsius.map_or(String::new(), |c| format!("{c:.0}°C · "));
                    p.text((Face::Text, 11.5), &gpu.name, Area { w: row.w - side, ..row }, theme.ink(0xD8), DT_LEFT);
                    p.text((Face::Strong, 11.5), &format!("{heat}{:.0}%", gpu.load), row, theme.ink(0xE8), DT_RIGHT);
                    let below = Area { y: row.y + p.px(14.0), h: p.px(16.0), ..row };
                    if let Some((used, total)) = gpu.memory {
                        p.text((Face::Text, 11.0), &format!("VRAM {} dari {}", size(used), size(total)), below, faint, DT_LEFT);
                    } else {
                        p.text((Face::Text, 11.0), "Memakai RAM bersama", below, faint, DT_LEFT);
                    }
                }
            }
            Card::Disk => {
                title(p, "Penyimpanan", "");
                for ((letter, used, total), k) in details.map_or(&[][..], |d| &d.drives).iter().zip(0..) {
                    let row = under(p, 30.0 * k as f32);
                    let share = *used as f32 / *total as f32;
                    p.text((Face::Strong, 11.5), &format!("{letter}:"), row, theme.ink(0xE8), DT_LEFT);
                    let text = format!("sisa {} dari {}", size(total - used), size(*total));
                    p.text((Face::Text, 11.5), &text, row, faint, DT_RIGHT);
                    let bar = Area { y: row.y + p.px(19.0), h: p.px(4.0), ..row };
                    p.canvas.fill(bar, bar.h, theme.ink(0x20));
                    let ink = if share >= 0.9 { 0xFFFF5F57 } else { tint };
                    p.canvas.fill(Area { w: (bar.w * share).max(bar.h), ..bar }, bar.h, ink);
                }
                if let Some(d) = details {
                    let row = under(p, 30.0 * d.drives.len() as f32);
                    let (read, write) = d.disk.unwrap_or_default();
                    p.text((Face::Text, 11.5), &format!("Baca {}", rate(read, false)), row, faint, DT_LEFT);
                    p.text((Face::Text, 11.5), &format!("Tulis {}", rate(write, false)), row, faint, DT_RIGHT);
                }
            }
            Card::Net => {
                let (down, up) = self.now.net.unwrap_or_default();
                title(p, "Internet", "");
                let recent = self.sampler.history(TRAIL, |s| s.net);
                let peak = recent.iter().map(|n| n.0.max(n.1)).fold(100.0 * 1024.0, f64::max);
                let line = |pick: fn(&(f64, f64)) -> f64| recent.iter().map(|n| (pick(n) / peak) as f32).collect::<Vec<_>>();
                let orange = 0xFFFFA24D;
                theme.curve(p.canvas, graph, &line(|n| n.0), TRAIL, tint);
                theme.curve(p.canvas, graph, &line(|n| n.1), TRAIL, orange);
                p.text((Face::Text, 10.5), &format!("puncak {}", rate(peak, self.bits)), inside, faint, DT_RIGHT);
                let row = under(p, GRAPH + 4.0);
                for (text, ink, at) in [(format!("↓ {}", rate(down, self.bits)), tint, 0.0), (format!("↑ {}", rate(up, self.bits)), orange, 0.5)] {
                    let dot = Area::circle(row.x + row.w * at + p.px(4.0), row.y + row.h / 2.0, p.px(3.0));
                    p.canvas.fill(dot, p.px(3.0), ink);
                    let text_area = Area { x: row.x + row.w * at + p.px(12.0), w: row.w * 0.5 - p.px(12.0), ..row };
                    p.text((Face::Strong, 11.5), &text, text_area, theme.ink(0xE8), DT_LEFT);
                }
            }
            Card::Battery => {
                let battery = self.now.battery;
                title(p, "Baterai", &percent(battery.map(|b| b.percent)));
                let bar = Area { y: body.y + p.px(3.0), h: p.px(6.0), ..body };
                p.canvas.fill(bar, bar.h, theme.ink(0x20));
                if let Some(b) = battery {
                    let ink = if b.percent <= 15.0 && !b.charging { 0xFFFF5F57 } else { tint };
                    p.canvas.fill(Area { w: (bar.w * b.percent / 100.0).max(bar.h), ..bar }, bar.h, ink);
                    let left = b.left.map(|s| format!("sisa {}", span(std::time::Duration::from_secs(s.into()))));
                    let text = if b.charging { "Tersambung ke charger".into() } else { left.unwrap_or("Sisa waktu sedang dihitung".into()) };
                    p.text((Face::Text, 11.5), &text, under(p, 14.0), faint, DT_LEFT);
                } else {
                    p.text((Face::Text, 11.5), "Komputer ini tidak punya baterai", under(p, 14.0), faint, DT_LEFT);
                }
            }
            Card::Fan => {
                title(p, "Kipas", "");
                for (name, source, y) in [("Prosesor", FanSource::Cpu, 0.0), ("GPU", FanSource::Gpu, 24.0)] {
                    let row = under(p, y);
                    let rpm = self.now.fans.and_then(|f| f.rpm(source));
                    p.text((Face::Text, 11.5), name, row, faint, DT_LEFT);
                    let text = rpm.map_or("tidak terbaca".into(), |n| format!("{} RPM", thousands(n)));
                    p.text((Face::Strong, 11.5), &text, row, theme.ink(0xE8), DT_RIGHT);
                    let bar = Area { y: row.y + p.px(17.0), h: p.px(3.0), ..row };
                    p.canvas.fill(bar, bar.h, theme.ink(0x20));
                    let share = (rpm.unwrap_or(0) as f32 / FULL_SPEED).min(1.0);
                    if share > 0.0 {
                        p.canvas.fill(Area { w: (bar.w * share).max(bar.h), ..bar }, bar.h, tint);
                    }
                }
            }
            Card::Processes => {
                p.text((Face::Strong, 12.5), "Paling berat", inside, theme.ink(0xF0), DT_LEFT);
                let width = p.px(38.0);
                for (label, action, on, at) in [("RAM", BY_MEMORY, self.by_memory, 0.0), ("CPU", BY_CPU, !self.by_memory, 1.0)] {
                    let tab = Area::new(inside.x + inside.w - width * (at + 1.0), inside.y + p.px(1.0), width - p.px(3.0), p.px(19.0));
                    let hover = p.hit(tab, action);
                    if on || hover {
                        p.canvas.fill(tab, p.px(5.0), theme.ink(if on { 0x20 } else { 0x10 }));
                    }
                    p.text((Face::Text, 11.0), label, tab, theme.ink(if on { 0xFF } else { 0x98 }), DT_CENTER);
                }
                let Some(d) = details else {
                    p.text((Face::Text, 11.5), "Membaca…", under(p, 0.0), faint, DT_LEFT);
                    return;
                };
                for (process, k) in heaviest(&d.processes, self.by_memory).into_iter().zip(0..) {
                    let row = under(p, LINE * k as f32 + 1.0);
                    let name = if process.count > 1 { format!("{} ({})", process.name, process.count) } else { process.name.clone() };
                    p.text((Face::Text, 11.5), &name, Area { w: row.w - p.px(94.0), ..row }, theme.ink(0xD8), DT_LEFT);
                    let share = format!("{:.1}%", process.cpu).replace('.', ",");
                    let (strong, weak) = (theme.ink(0xF0), faint);
                    let cpu = Area { x: row.x + row.w - p.px(94.0), w: p.px(38.0), ..row };
                    p.text((Face::Text, 11.5), &share, cpu, if self.by_memory { weak } else { strong }, DT_RIGHT);
                    let ink = if self.by_memory { strong } else { weak };
                    p.text((Face::Text, 11.5), &size(process.memory), Area { x: cpu.x + cpu.w, w: p.px(56.0), ..row }, ink, DT_RIGHT);
                }
            }
        }
    }
}

impl Panel for SystemPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let (places, height) = self.places();
        let columns = places.iter().map(|p| p.0 + 1).max().unwrap_or(1) as f32;
        let height = if self.cards.is_empty() { 60.0 } else { height };
        (theme.px(2.0 * PAD + columns * (CARD + GAP) - GAP).round(), theme.px(HEADER + height + PAD).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let row = Area::new(frame.x + p.px(PAD + 2.0), frame.y + p.px(8.0), frame.w - p.px(2.0 * PAD + 2.0), p.px(26.0));
        p.text((Face::Strong, 13.5), "Sistem", row, theme.ink(0xF4), DT_LEFT);
        if let Some(d) = &self.details {
            let offset = theme.measure(Face::Strong, 13.5, "Sistem") + p.px(9.0);
            let text = Area { x: row.x + offset, w: row.w - offset - p.px(56.0), ..row };
            p.text((Face::Text, 11.0), &format!("menyala {}", span(d.uptime)), text, theme.ink(0x90), DT_LEFT);
        }
        let side = p.px(24.0);
        let right = row.x + row.w - side;
        p.icon_button('\u{E9D9}', Area::new(right, row.y + p.px(1.0), side, side), TASK_MANAGER);
        p.icon_button('\u{E713}', Area::new(right - side - p.px(2.0), row.y + p.px(1.0), side, side), EDIT);

        let origin = (frame.x + p.px(PAD), frame.y + p.px(HEADER));
        if self.cards.is_empty() {
            let area = Area::new(origin.0, origin.1, frame.w - p.px(2.0 * PAD), p.px(60.0));
            p.text((Face::Text, 12.0), "Klik kanan modulnya, lalu pilih yang digabung", area, theme.ink(0x90), DT_CENTER);
        }
        let (places, _) = self.places();
        for ((card, (column, y)), k) in self.cards.iter().zip(places).zip(0..) {
            let x = origin.0 + p.px((CARD + GAP) * column as f32);
            let a = Area::new(x, origin.1 + p.px(y), p.px(CARD), p.px(self.height(*card)));
            p.canvas.fill(a, p.px(9.0), theme.ink(0x0C));
            p.hits.push((a, MODULE + k));
            self.paint_card(p, a, *card);
        }
    }

    fn click(&mut self, action: u32) -> Response {
        match action {
            TASK_MANAGER => {
                platform::open("taskmgr.exe", "");
                Response::Close
            }
            EDIT => Response::Settings(self.only.unwrap_or(SYSTEM)),
            BY_CPU | BY_MEMORY => {
                self.by_memory = action == BY_MEMORY;
                Response::Stay
            }
            _ => Response::Stay,
        }
    }

    fn module_at(&self, action: u32) -> Option<usize> {
        *self.modules.get(action.checked_sub(MODULE)? as usize)?
    }

    fn refresh(&mut self, modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        self.sampler.watch();
        let cards = self.cards.clone();
        self.configure(cfg);
        // Kartu suhu GPU menyatu dengan kartu GPU, jadi menunya milik yang benar-benar dipakai.
        let owner = |card: &Card| match card {
            Card::Processes => None,
            Card::Gpu if self.only == Some("gpu_temp") || !cfg.shows("gpu") => modules.iter().position(|m| m.id() == "gpu_temp"),
            card => modules.iter().position(|m| m.id() == card.id()),
        };
        self.modules = self.cards.iter().map(owner).collect();
        let now = self.sampler.latest.lock().unwrap().clone();
        let details = self.sampler.details.lock().unwrap().clone();
        let same = |a: &Option<Arc<Details>>, b: &Option<Arc<Details>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        let changed = cards != self.cards || !Arc::ptr_eq(&now, &self.now) || !same(&details, &self.details);
        (self.now, self.details) = (now, details.or(self.details.take()));
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::render;
    use super::*;
    use crate::config::STATS;

    #[test]
    fn cards_fill_two_columns() {
        assert_eq!(columns(&[100.0]).0, [(0, 0.0)]);
        assert_eq!(columns(&[100.0, 40.0, 30.0]).0, [(0, 0.0), (1, 0.0), (1, 48.0)]);
        assert_eq!(columns(&[100.0, 40.0, 30.0]).1, 100.0);
    }

    #[test]
    fn everything_together_still_fits_a_small_screen() {
        let mut cfg = Config { modules: STATS.map(String::from).to_vec(), ..Config::default() };
        cfg.system.items = STATS.map(String::from).to_vec();
        let sampler = Sampler::start(&cfg);
        let mut panel = SystemPanel::new(sampler.clone(), None, &cfg);
        let started = std::time::Instant::now();
        while panel.details.is_none() && started.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            panel.refresh(&[], &cfg);
        }
        assert!(panel.details.is_some());
        let (hits, size) = render(&mut panel, None);
        assert!(size.1 < 680.0, "{size:?}");
        assert!(hits.iter().all(|(a, _)| a.x >= 0.0 && a.x + a.w <= size.0 + 0.5 && a.y + a.h <= size.1 + 0.5));
        let alone = SystemPanel::new(sampler, Some("gpu_temp"), &cfg);
        assert_eq!(alone.cards, [Card::Gpu]);
    }

    #[test]
    fn heavy_processes_come_first() {
        let process = |name: &str, cpu, memory| Process { name: name.into(), cpu, memory, count: 1 };
        let list = [process("a", 1.0, 900), process("b", 7.0, 10), process("c", 1.0, 950)];
        let names = |by| heaviest(&list, by).iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!((names(false), names(true)), (vec!["b".into(), "c".into(), "a".into()], vec!["c".into(), "a".into(), "b".into()]));
    }
}
