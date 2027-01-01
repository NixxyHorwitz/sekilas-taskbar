//! Penjaga laptop: diam selama semuanya wajar, lalu menyebut penyebabnya saat laptop mulai berat.

use super::details::{Process, size};
use super::stats::{Alert, Sampler, Snapshot, drives_in_use};
use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, Notice, Reading, Style, TEXT_STYLES, compose, glyph};
use crate::config::{Config, GuardConfig};
use crate::platform;
use crate::popup::Panel;
use crate::popup::guard::GuardPanel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const AMBER: u32 = 0xD97A1E;
const GREEN: u32 = 0x1F9D72;
const NOTIFY: u32 = 0;
const HIDE_CALM: u32 = 1;
const LIMITS: u32 = 2;

/// Isi drive jarang berubah, jadi cukup dilihat sesekali.
const LOOK_AT_DRIVES: Duration = Duration::from_secs(300);
/// Selama ada masalah, aplikasi terberatnya dicek lagi dengan jeda ini.
const LOOK_AT_APPS: Duration = Duration::from_secs(30);
/// Peringatan tetap dikirim tanpa nama aplikasi kalau rinciannya tidak datang selama ini.
const WAIT_FOR_NAME: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Memory,
    Processor,
    Heat,
    Drive,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Memory, Self::Processor, Self::Heat, Self::Drive];

    /// Berapa lama batasnya harus terlewati sebelum dianggap masalah.
    fn patience(self) -> Duration {
        Duration::from_secs(match self {
            Self::Memory | Self::Heat => 10,
            // Membuka aplikasi berat memang membuat prosesor sibuk sebentar.
            Self::Processor => 30,
            Self::Drive => 0,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub kind: Kind,
    /// "RAM 95%"
    pub title: String,
    /// "95%"
    short: String,
    /// "Chrome 4,1 GB", kalau penyebabnya diketahui.
    pub cause: Option<String>,
}

impl Trouble {
    pub fn example() -> Self {
        Self { kind: Kind::Memory, title: "RAM 95%".into(), short: "95%".into(), cause: Some("Chrome 4,1 GB".into()) }
    }

    pub fn advice(&self) -> String {
        match (&self.cause, self.kind) {
            (Some(cause), _) => cause.clone(),
            (None, Kind::Drive) => "Hampir penuh".into(),
            (None, Kind::Heat) => "Terlalu panas".into(),
            (None, _) => "Hampir habis".into(),
        }
    }
}

/// Nama proses yang enak dibaca.
pub fn friendly(name: &str) -> String {
    const KNOWN: [(&str, &str); 14] = [
        ("explorer", "File Explorer"), ("windowsterminal", "Terminal"), ("devenv", "Visual Studio"), ("powerpnt", "PowerPoint"),
        ("mspaint", "Paint"), ("olk", "Outlook"),
        ("msedge", "Edge"), ("msedgewebview2", "WebView Edge"), ("code", "VS Code"), ("winword", "Word"), ("vmmem", "WSL"),
        ("vmmemwsl", "WSL"), ("javaw", "Java"), ("msmpeng", "Windows Defender"),
    ];
    let lower = name.to_lowercase();
    if let Some((_, known)) = KNOWN.iter().find(|(id, _)| *id == lower) {
        return known.to_string();
    }
    let mut letters = name.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

/// Bagian Windows sendiri, yang tidak bisa dibereskan pengguna.
fn is_windows(name: &str) -> bool {
    const PARTS: [&str; 9] =
        ["sistem", "system", "registry", "memory compression", "memcompression", "svchost", "dwm", "csrss", "secure system"];
    PARTS.contains(&name.to_lowercase().as_str())
}

/// Aplikasi terberat, tanpa bagian Windows.
pub fn heaviest(processes: &[Process], by_memory: bool, count: usize) -> Vec<Process> {
    let mut apps: Vec<_> = processes.iter().filter(|p| !is_windows(&p.name)).cloned().collect();
    if by_memory {
        apps.sort_by(|a, b| b.memory.cmp(&a.memory));
    } else {
        apps.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
    }
    apps.truncate(count);
    apps
}

/// Nilai dan batas satu masalah. `None` kalau tidak bisa dibaca.
fn reading(kind: Kind, snapshot: &Snapshot, drive: Option<&(String, f32)>, cfg: &GuardConfig) -> Option<(f32, u32)> {
    match kind {
        Kind::Memory => Some((snapshot.ram?, cfg.ram)),
        Kind::Processor => Some((snapshot.cpu?, cfg.cpu)),
        Kind::Heat => Some((snapshot.gpus.iter().filter_map(|g| g.celsius).reduce(f32::max)?, cfg.temperature)),
        Kind::Drive => Some((drive?.1, cfg.disk)),
    }
}

/// Masalah yang sedang terjadi, dipakai bersama dengan pop-upnya.
pub type Troubles = Arc<Mutex<Vec<Trouble>>>;

pub struct Guard {
    sampler: Arc<Sampler>,
    serial: u32,
    alerts: [Alert; 4],
    troubles: Troubles,
    /// Masalah yang menunggu nama penyebabnya sebelum diberitahukan.
    waiting: Option<(Kind, Instant)>,
    /// Drive yang paling penuh.
    drive: Option<(String, f32)>,
    looked_at_drives: Option<Instant>,
    looked_at_apps: Option<Instant>,
}

impl Guard {
    pub fn new(sampler: Arc<Sampler>) -> Self {
        Self {
            sampler,
            serial: 0,
            alerts: Default::default(),
            troubles: Troubles::default(),
            waiting: None,
            drive: None,
            looked_at_drives: None,
            looked_at_apps: None,
        }
    }

    /// Memeriksa satu pembacaan.
    fn check(&mut self, snapshot: &Snapshot, cfg: &GuardConfig, now: Instant) {
        let mut troubles = Vec::new();
        let (mut suspects, old) = (false, self.troubles.lock().unwrap().clone());
        for kind in Kind::ALL {
            let alert = &mut self.alerts[kind as usize];
            let Some((value, limit)) = reading(kind, snapshot, self.drive.as_ref(), cfg) else {
                *alert = Alert::default();
                continue;
            };
            let value = value.round();
            if alert.lasting(value - limit as f32, kind.patience(), now) {
                self.waiting.get_or_insert((kind, now));
            }
            let lasted = alert.lasted(now);
            let blames_apps = matches!(kind, Kind::Memory | Kind::Processor);
            suspects |= blames_apps && lasted.is_some_and(|t| t + Duration::from_secs(4) >= kind.patience());
            if lasted.is_none_or(|t| t < kind.patience()) {
                continue;
            }
            let short = format!("{value:.0}{}", if kind == Kind::Heat { "°" } else { "%" });
            let name = match (kind, &self.drive) {
                (Kind::Memory, _) => "RAM",
                (Kind::Processor, _) => "CPU",
                (Kind::Heat, _) => "GPU",
                (_, drive) => &format!("Disk {}:", drive.as_ref().map_or("", |d| &d.0)),
            };
            let cause = old.iter().find(|t| t.kind == kind).and_then(|t| t.cause.clone());
            troubles.push(Trouble { kind, title: format!("{name} {short}"), short, cause });
        }
        if suspects && self.looked_at_apps.is_none_or(|at| now.duration_since(at) >= LOOK_AT_APPS) {
            self.looked_at_apps = Some(now);
            self.sampler.watch();
        }
        if !suspects {
            self.looked_at_apps = None;
        }
        *self.troubles.lock().unwrap() = troubles;
    }

    /// Mengisi nama penyebab dari rincian yang baru dibaca.
    fn blame(&self, processes: &[Process]) {
        for trouble in self.troubles.lock().unwrap().iter_mut() {
            let app = |by_memory| heaviest(processes, by_memory, 1).pop();
            trouble.cause = match trouble.kind {
                Kind::Memory => app(true).map(|p| format!("{} {}", friendly(&p.name), size(p.memory))),
                Kind::Processor => app(false).filter(|p| p.cpu >= 1.0).map(|p| format!("{} {:.0}%", friendly(&p.name), p.cpu)),
                _ => continue,
            };
        }
    }

    /// Peringatan yang sudah siap dikirim.
    fn announce(&mut self, now: Instant) -> Option<Notice> {
        let (kind, since) = self.waiting?;
        let troubles = self.troubles.lock().unwrap();
        let Some(trouble) = troubles.iter().find(|t| t.kind == kind) else {
            self.waiting = None;
            return None;
        };
        let named = trouble.cause.is_some() || matches!(kind, Kind::Heat | Kind::Drive);
        if !named && now.duration_since(since) < WAIT_FOR_NAME {
            return None;
        }
        self.waiting = None;
        let body = match (kind, &trouble.cause) {
            (Kind::Memory, Some(cause)) => format!("Paling banyak dipakai {cause}. Klik untuk membereskan."),
            (Kind::Processor, Some(cause)) => format!("Paling sibuk {cause}. Klik untuk membereskan."),
            (Kind::Heat, _) => "GPU terlalu panas. Cek ventilasi laptop, atau tutup aplikasi berat.".into(),
            (Kind::Drive, _) => "Ruangnya hampir habis. Klik untuk membereskan.".into(),
            _ => "Klik untuk melihat aplikasi yang paling berat.".into(),
        };
        Some(Notice { title: trouble.title.clone(), body, silent: false })
    }
}

fn show(trouble: Option<&Trouble>, summary: &str, style: &str, detail: Detail) -> Vec<Element> {
    let glyph = glyph("guard");
    let Some(trouble) = trouble else {
        // Selama aman cukup sebuah perisai; yang rinci hanya kalau memang diminta.
        let icon = || Element::Icon { glyph, action: 0 };
        return match (style, detail) {
            (_, Detail::Full) => {
                let reading = Reading { glyph, color: Some(GREEN), value: "Aman", short: "Aman", widest: "", caption: summary, action: 0 };
                compose(style, detail, reading)
            }
            ("lencana", _) => vec![Element::Mark { mark: Mark::Badge { glyph, color: Some(GREEN) }, action: 0 }],
            ("kartu", _) => vec![Element::Back { tint: None }, icon()],
            _ => vec![icon()],
        };
    };
    let value = if style == "besar" { &trouble.short } else { &trouble.title };
    let cause = trouble.advice();
    let caption = if style == "besar" { format!("{} · {cause}", trouble.title) } else { cause };
    let reading = Reading { glyph: '\u{E7BA}', color: Some(AMBER), value, short: &trouble.short, widest: "", caption: &caption, action: 0 };
    compose(style, detail, reading)
}

impl Module for Guard {
    fn id(&self) -> &'static str {
        "guard"
    }

    fn name(&self) -> &'static str {
        "Penjaga laptop"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let troubles = self.troubles.lock().unwrap();
        if troubles.is_empty() && cfg.guard.hide_calm {
            return Vec::new();
        }
        let latest = self.sampler.latest.lock().unwrap();
        let percent = |v: Option<f32>| v.map_or("–".into(), |v| format!("{v:.0}%"));
        let summary = format!("RAM {} · CPU {}", percent(latest.ram), percent(latest.cpu));
        show(troubles.first(), &summary, self.style(cfg), detail)
    }

    fn example(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        show(Some(&Trouble::example()), "", self.style(cfg), detail)
    }

    fn resting(&self, _cfg: &Config) -> bool {
        self.troubles.lock().unwrap().is_empty()
    }

    fn headline(&self, _cfg: &Config) -> Option<String> {
        self.troubles.lock().unwrap().first().map(|t| format!("{} · {}", t.title, t.advice()))
    }

    fn rank(&self, _cfg: &Config) -> u8 {
        if self.troubles.lock().unwrap().is_empty() { 0 } else { 88 }
    }

    fn styles(&self) -> &'static [Style] {
        TEXT_STYLES
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if !cfg.runs(self.id()) {
            self.troubles.lock().unwrap().clear();
            return None;
        }
        let snapshot = self.sampler.latest.lock().unwrap().clone();
        if snapshot.serial == self.serial {
            return None;
        }
        self.serial = snapshot.serial;
        let now = Instant::now();
        if self.looked_at_drives.is_none_or(|at| now.duration_since(at) >= LOOK_AT_DRIVES) {
            self.looked_at_drives = Some(now);
            self.drive = drives_in_use().into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        }
        self.check(&snapshot, &cfg.guard, now);
        let details = self.sampler.details.lock().unwrap().clone();
        // Di pembacaan pertama, beban tiap proses belum terhitung.
        if let Some(details) = details.filter(|d| d.processes.iter().any(|p| p.cpu > 0.0)) {
            self.blame(&details.processes);
        }
        self.announce(now).filter(|_| cfg.guard.notify)
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(GuardPanel::new(self.sampler.clone(), self.troubles.clone())))
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Ingatkan kalau ada masalah", NOTIFY, cfg.guard.notify),
            MenuEntry::new("", "Sembunyikan saat aman", HIDE_CALM, cfg.guard.hide_calm),
            MenuEntry::action("", '\u{E713}', "Atur batasnya", LIMITS),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        match id {
            NOTIFY => cfg.guard.notify = !cfg.guard.notify,
            HIDE_CALM => cfg.guard.hide_calm = !cfg.guard.hide_calm,
            _ => platform::open_settings("guard"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, cpu: f32, megabytes: u64) -> Process {
        Process { name: name.into(), cpu, memory: megabytes << 20, count: 1 }
    }

    #[test]
    fn the_heaviest_app_is_blamed_once() {
        let cfg = Config { modules: Vec::new(), ..Config::default() };
        let mut guard = Guard::new(Sampler::start(&cfg));
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let busy = |ram, cpu| Snapshot { ram: Some(ram), cpu: Some(cpu), ..Snapshot::default() };
        let processes = [app("Memory Compression", 0.0, 9000), app("chrome", 3.0, 4200), app("code", 40.0, 900)];
        let limits = GuardConfig::default();
        guard.check(&busy(95.0, 20.0), &limits, at(0));
        assert!(guard.troubles.lock().unwrap().is_empty() && guard.looked_at_apps.is_none());
        // Penyebabnya sudah dicari sebelum peringatannya jatuh tempo.
        guard.check(&busy(95.0, 20.0), &limits, at(7));
        assert!(guard.looked_at_apps.is_some());
        guard.check(&busy(95.0, 20.0), &limits, at(10));
        assert!(guard.announce(at(10)).is_none());
        guard.blame(&processes);
        let notice = guard.announce(at(11)).unwrap();
        assert_eq!((notice.title.as_str(), notice.body.contains("Chrome 4,1 GB")), ("RAM 95%", true));
        guard.check(&busy(96.0, 99.0), &limits, at(20));
        assert!(guard.announce(at(20)).is_none());
        // Namanya bertahan walaupun rinciannya sudah tidak dibaca lagi.
        assert_eq!(guard.troubles.lock().unwrap()[0].cause.as_deref(), Some("Chrome 4,1 GB"));
        // Prosesor sibuk baru jadi masalah setelah setengah menit.
        guard.check(&busy(50.0, 99.0), &limits, at(49));
        assert!(guard.troubles.lock().unwrap().is_empty());
        guard.check(&busy(50.0, 99.0), &limits, at(50));
        guard.blame(&processes);
        assert!(guard.announce(at(50)).unwrap().body.contains("VS Code 40%"));
        // Rincian tidak pernah datang: tetap diberitahukan, tanpa nama.
        guard.check(&busy(50.0, 10.0), &limits, at(60));
        guard.check(&busy(97.0, 10.0), &limits, at(61));
        guard.check(&busy(97.0, 10.0), &limits, at(71));
        assert!(guard.announce(at(72)).is_none() && guard.announce(at(78)).is_some());
    }

    #[test]
    fn hot_gpus_and_full_drives_count_too() {
        let cfg = Config { modules: Vec::new(), ..Config::default() };
        let mut guard = Guard::new(Sampler::start(&cfg));
        guard.drive = Some(("D".into(), 97.0));
        guard.check(&Snapshot::default(), &GuardConfig::default(), Instant::now());
        assert_eq!(guard.troubles.lock().unwrap()[0].title, "Disk D: 97%");
        assert!(guard.announce(Instant::now()).is_some());
    }

    #[test]
    fn names_are_readable() {
        assert_eq!(["chrome", "msedge", "vmmemWSL", "é", ""].map(friendly), ["Chrome", "Edge", "WSL", "É", ""]);
    }
}
