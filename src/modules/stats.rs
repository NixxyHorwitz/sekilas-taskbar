//! CPU, RAM, GPU, suhu GPU, disk, dan baterai. Dibaca di satu thread latar yang dipakai bersama.

use super::fan::{FanSensor, Fans};
use super::gpu::{Gpus, Reading};
use super::{Clicked, Detail, Element, EntryKind, MenuEntry, Module, Notice};
use crate::config::{Config, Shape, parse_color};
use crate::platform;
use crate::render::HISTORY;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Performance::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{HSTRING, PCWSTR, w};

const AUTO: &str = "auto";
/// Dari pdh.h; belum tersedia di crate `windows`.
const PDH_FMT_NOCAP100: u32 = 0x8000;
/// Dari winbase.h.
const DRIVE_FIXED: u32 = 3;

#[derive(Default)]
pub struct Snapshot {
    /// Bertambah tiap pembacaan, supaya riwayat grafik tidak mencatat sampel yang sama dua kali.
    serial: u32,
    cpu: Option<f32>,
    ram: Option<f32>,
    gpus: Vec<Reading>,
    disk: Option<f32>,
    battery: Option<Battery>,
    /// Byte per detik, turun lalu naik.
    pub net: Option<(f64, f64)>,
    pub fans: Option<Fans>,
}

#[derive(Clone, Copy, PartialEq)]
struct Battery {
    percent: f32,
    charging: bool,
}

/// Modul yang sumber datanya perlu dibuka. Urutannya menentukan bit di `Sampler::wanted`.
const SOURCES: [&str; 7] = ["cpu", "gpu", "gpu_temp", "disk", "battery", "net", "fan"];

pub struct Sampler {
    pub latest: Mutex<Snapshot>,
    refresh_ms: AtomicU32,
    wanted: AtomicU32,
    drive: Mutex<String>,
}

impl Sampler {
    pub fn start(cfg: &Config) -> Arc<Self> {
        let sampler = Arc::new(Self {
            latest: Mutex::default(),
            refresh_ms: AtomicU32::new(0),
            wanted: AtomicU32::new(0),
            drive: Mutex::default(),
        });
        sampler.configure(cfg);
        let worker = sampler.clone();
        std::thread::spawn(move || worker.run());
        sampler
    }

    fn configure(&self, cfg: &Config) {
        self.refresh_ms.store(cfg.refresh_ms, Relaxed);
        let wanted = SOURCES.iter().zip(0..).map(|(id, bit)| u32::from(cfg.shows(id)) << bit).sum();
        self.wanted.store(wanted, Relaxed);
        let mut drive = self.drive.lock().unwrap();
        if *drive != cfg.disk.drive {
            drive.clone_from(&cfg.disk.drive);
        }
    }

    fn run(&self) {
        // Sumber hanya dibuka kalau modulnya dipakai.
        let (mut cpu, mut gpus, mut fan_sensor) = (None, None, None);
        let (mut traffic, mut fans) = (None, None);
        let mut serial = 0;
        loop {
            serial += 1;
            let wanted = self.wanted.load(Relaxed);
            let want = |id: &str| SOURCES.iter().zip(0..).any(|(s, bit)| *s == id && wanted >> bit & 1 == 1);
            let (want_gpu, want_temp) = (want("gpu"), want("gpu_temp"));
            let refresh = self.refresh_ms.load(Relaxed);
            // Driver kipas cukup lambat menjawab, dan putarannya tidak berubah secepat itu.
            if !want("fan") {
                fans = None;
            } else if fans.is_none() || refresh >= 2000 || serial % 2 == 0 {
                fans = fan_sensor.get_or_insert_with(FanSensor::open).as_ref().and_then(FanSensor::read);
            }
            let snapshot = Snapshot {
                serial,
                cpu: if want("cpu") {
                    cpu.get_or_insert_with(CpuCounter::open).as_ref().and_then(CpuCounter::read)
                } else {
                    None
                },
                ram: ram_percent(),
                gpus: if want_gpu || want_temp {
                    gpus.get_or_insert_with(Gpus::open).as_mut().map_or(Vec::new(), |g| g.read(want_temp))
                } else {
                    Vec::new()
                },
                disk: if want("disk") { disk_percent(&self.drive.lock().unwrap().clone()) } else { None },
                battery: if want("battery") { battery() } else { None },
                net: if want("net") { net_rate(&mut traffic) } else { None },
                fans,
            };
            *self.latest.lock().unwrap() = snapshot;
            platform::wake();
            std::thread::sleep(Duration::from_millis(refresh.into()));
        }
    }
}

/// Counter yang sama dengan yang dipakai Task Manager.
struct CpuCounter {
    query: isize,
    counter: isize,
}

impl CpuCounter {
    fn open() -> Option<Self> {
        let (mut query, mut counter) = (0, 0);
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let path = w!("\\Processor Information(_Total)\\% Processor Utility");
            if PdhAddEnglishCounterW(query, path, 0, &mut counter) != 0 {
                PdhCloseQuery(query);
                return None;
            }
            // Counter berbasis selisih, jadi sampel pertama hanya jadi pembanding.
            PdhCollectQueryData(query);
        }
        Some(Self { query, counter })
    }

    fn read(&self) -> Option<f32> {
        let format = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100);
        let mut value = PDH_FMT_COUNTERVALUE::default();
        unsafe {
            (PdhCollectQueryData(self.query) == 0
                && PdhGetFormattedCounterValue(self.counter, format, None, &mut value) == 0)
                .then(|| value.Anonymous.doubleValue.clamp(0.0, 100.0) as f32)
        }
    }
}

fn ram_percent() -> Option<f32> {
    let mut status =
        MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.dwMemoryLoad as f32)
}

/// Huruf semua drive tetap di komputer ini.
pub fn drives() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| mask >> bit & 1 == 1)
        .map(|(_, letter)| letter.to_string())
        .filter(|letter| unsafe { GetDriveTypeW(&HSTRING::from(format!("{letter}:\\"))) } == DRIVE_FIXED)
        .collect()
}

fn disk_percent(drive: &str) -> Option<f32> {
    let (mut total, mut free) = (0u64, 0u64);
    let root = HSTRING::from(format!("{drive}:\\"));
    unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
    (total > 0).then(|| ((total - free) as f64 / total as f64 * 100.0) as f32)
}

/// `None` berarti komputer ini tidak punya baterai.
fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    (status.BatteryLifePercent <= 100)
        .then(|| Battery { percent: status.BatteryLifePercent.into(), charging: status.ACLineStatus == 1 })
}

/// Selisih penghitung semua kartu jaringan fisik sejak pembacaan sebelumnya.
fn net_rate(previous: &mut Option<(Instant, u64, u64)>) -> Option<(f64, f64)> {
    let (mut down, mut up) = (0, 0);
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for row in rows {
            // Bit pertama menandai perangkat keras. Adapter VPN dan virtual akan terhitung dobel.
            if row.InterfaceAndOperStatusFlags._bitfield & 1 == 1 && row.OperStatus == IfOperStatusUp {
                down += row.InOctets;
                up += row.OutOctets;
            }
        }
        FreeMibTable(table.cast());
    }
    let now = Instant::now();
    let (then, old_down, old_up) = previous.replace((now, down, up))?;
    let seconds = now.duration_since(then).as_secs_f64().max(0.001);
    // Penghitung bisa mundur saat kartu jaringan dimatikan.
    Some((down.saturating_sub(old_down) as f64 / seconds, up.saturating_sub(old_up) as f64 / seconds))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Cpu,
    Ram,
    Gpu,
    GpuTemp,
    Disk,
    Battery,
}

/// Modul yang tampilannya mengikuti `[looks]`.
pub const LOOK_IDS: [&str; 7] = ["cpu", "ram", "gpu", "gpu_temp", "disk", "battery", "fan"];
/// Indikator yang bentuknya sama, jadi ikut diringkas bersama.
pub const GAUGES: &[&str] = &["cpu", "ram", "gpu", "gpu_temp", "disk", "battery"];
/// Peringatan baru dikirim setelah batasnya terlewati selama ini.
const ALERT_AFTER: Duration = Duration::from_secs(10);
/// Seberapa jauh nilainya harus kembali sebelum peringatan berikutnya boleh muncul.
const ALERT_REARM: f32 = 5.0;

// Id menu. Pilihan GPU memakai 0 (otomatis) sampai 99.
const SHAPE: u32 = 100;
const COLOR: u32 = 200;
const LABEL: u32 = 400;
const CARD: u32 = 401;
const COPY_LOOK: u32 = 402;

pub const SHAPES: [(Shape, &str); 5] = [
    (Shape::Bar, "Batang tegak"),
    (Shape::Ring, "Cincin"),
    (Shape::Line, "Garis mendatar"),
    (Shape::Graph, "Grafik berjalan"),
    (Shape::Text, "Angka saja"),
];
pub const COLORS: [(&str, &str); 9] = [
    (AUTO, "Otomatis (ikut beban)"),
    ("#4CC2FF", "Biru"),
    ("#2ED3B7", "Toska"),
    ("#6CCB5F", "Hijau"),
    ("#FFC83D", "Kuning"),
    ("#FF8C42", "Oranye"),
    ("#FF6B8B", "Merah muda"),
    ("#B58CFF", "Ungu"),
    ("#FFFFFF", "Putih"),
];

pub struct Stat {
    kind: Kind,
    sampler: Arc<Sampler>,
    history: VecDeque<f32>,
    serial: u32,
    alert: Alert,
}

impl Stat {
    pub fn new(kind: Kind, sampler: Arc<Sampler>) -> Self {
        Self { kind, sampler, history: VecDeque::new(), serial: 0, alert: Alert::default() }
    }

    /// Nilai yang ditampilkan, sudah dibulatkan supaya widget hanya digambar saat angkanya berubah.
    fn value(&self, snapshot: &Snapshot, cfg: &Config) -> Option<f32> {
        let value = match self.kind {
            Kind::Cpu => snapshot.cpu,
            Kind::Ram => snapshot.ram,
            Kind::Gpu => pick(&snapshot.gpus, &cfg.gpu, |g| Some(g.load)),
            Kind::GpuTemp => pick(&snapshot.gpus, &cfg.gpu, |g| g.celsius),
            Kind::Disk => snapshot.disk,
            Kind::Battery => snapshot.battery.map(|b| b.percent),
        };
        value.map(f32::round)
    }
}

#[derive(Default)]
struct Alert {
    since: Option<Instant>,
    sent: bool,
}

impl Alert {
    /// `excess` adalah seberapa jauh nilai melewati batas; negatif berarti masih aman.
    fn update(&mut self, excess: f32, now: Instant) -> bool {
        if excess < 0.0 {
            self.since = None;
            self.sent &= excess > -ALERT_REARM;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        let due = !self.sent && now.duration_since(since) >= ALERT_AFTER;
        self.sent |= due;
        due
    }
}

/// Nilai GPU pilihan pengguna, atau yang tertinggi kalau tidak ada.
fn pick(gpus: &[Reading], wanted: &str, field: impl Fn(&Reading) -> Option<f32>) -> Option<f32> {
    gpus.iter()
        .find(|g| g.name == wanted)
        .and_then(&field)
        .or_else(|| gpus.iter().filter_map(&field).reduce(f32::max))
}

impl Module for Stat {
    fn id(&self) -> &'static str {
        LOOK_IDS[self.kind as usize]
    }

    fn name(&self) -> &'static str {
        ["CPU", "RAM", "GPU", "Suhu GPU", "Penyimpanan", "Baterai"][self.kind as usize]
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let snapshot = self.sampler.latest.lock().unwrap();
        let value = self.value(&snapshot, cfg);
        if self.kind == Kind::Battery && value.is_none() && snapshot.serial > 0 {
            return Vec::new();
        }
        let level = value.unwrap_or(0.0) / 100.0;
        let (label, heat) = match self.kind {
            // Untuk baterai, yang gawat justru saat hampir habis.
            Kind::Battery if snapshot.battery.is_some_and(|b| b.charging) => ("Cas".into(), 0.0),
            Kind::Battery => ("Baterai".into(), if level <= 0.15 { 1.0 } else if level <= 0.3 { 0.8 } else { 0.0 }),
            Kind::Disk => (format!("{}:", cfg.disk.drive), level),
            _ => (["CPU", "RAM", "GPU", "Suhu"][self.kind as usize].into(), level),
        };
        let mut look = cfg.look(self.id());
        if detail == Detail::Compact {
            // Bentuk yang lebih sempit, tapi labelnya tetap ada supaya jelas ini indikator apa.
            look.shape = if look.shape == Shape::Graph { Shape::Bar } else { Shape::Text };
            (look.label, look.card) = (true, false);
        }
        let tile = detail == Detail::Mini;
        let unit = if tile { "" } else if self.kind == Kind::GpuTemp { "°C" } else { "%" };
        vec![Element::Gauge {
            label,
            value: value.map_or("–".into(), |v| format!("{v:.0}{unit}")),
            widest: if tile { "100" } else { "100%" },
            level,
            heat,
            history: if look.shape == Shape::Graph { self.history.iter().copied().collect() } else { Vec::new() },
            look,
            tile,
            action: 0,
        }]
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        self.sampler.configure(cfg);
        let snapshot = self.sampler.latest.lock().unwrap();
        let mut notice = None;
        if snapshot.serial != self.serial {
            let value = self.value(&snapshot, cfg);
            let limit = cfg.alerts.get(self.id()).filter(|_| cfg.shows(self.id())).map(|&l| l as f32);
            if let (Some(value), Some(limit)) = (value, limit) {
                let charging = snapshot.battery.is_some_and(|b| b.charging);
                let (excess, text) = match self.kind {
                    Kind::Battery if charging => (-ALERT_REARM, String::new()),
                    Kind::Battery => (limit - value, format!("Baterai tinggal {value:.0}%.")),
                    Kind::GpuTemp => (value - limit, format!("Suhu GPU {value:.0}°C, batasnya {limit:.0}°C.")),
                    _ => (value - limit, format!("Sudah {value:.0}%, batasnya {limit:.0}%.")),
                };
                if self.alert.update(excess, Instant::now()) {
                    notice = Some(Notice { title: format!("Peringatan {}", self.name()), body: text, silent: false });
                }
            } else {
                self.alert = Alert::default();
            }
            self.serial = snapshot.serial;
            if let Some(value) = value {
                self.history.push_back(value / 100.0);
            }
            if self.history.len() > HISTORY {
                self.history.pop_front();
            }
        }
        notice
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        match self.kind {
            Kind::Disk => platform::open("ms-settings:storagesense", ""),
            Kind::Battery => platform::open("ms-settings:powersleep", ""),
            _ => platform::open("taskmgr.exe", ""),
        }
        Clicked::Done
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let look = cfg.look(self.id());
        let mut items = Vec::new();
        if matches!(self.kind, Kind::Gpu | Kind::GpuTemp) {
            let gpus = &self.sampler.latest.lock().unwrap().gpus;
            let known = gpus.iter().any(|g| g.name == cfg.gpu);
            let group = "GPU yang dipantau";
            items.push(MenuEntry::new(group, "Tersibuk (otomatis)", 0, !known));
            for (gpu, id) in gpus.iter().zip(1..) {
                items.push(MenuEntry::new(group, &gpu.name, id, gpu.name == cfg.gpu));
            }
        }
        for ((shape, name), id) in SHAPES.into_iter().zip(SHAPE..) {
            items.push(MenuEntry::new("Gaya", name, id, look.shape == shape));
        }
        for ((color, name), id) in COLORS.into_iter().zip(COLOR..) {
            let entry = MenuEntry::new("Warna", name, id, look.color.eq_ignore_ascii_case(color));
            items.push(MenuEntry { kind: EntryKind::Color(parse_color(color)), ..entry });
        }
        items.push(MenuEntry::new("", "Tampilkan label", LABEL, look.label));
        items.push(MenuEntry::new("", "Latar kartu", CARD, look.card));
        items.push(MenuEntry::action("", '\u{E8C8}', "Pakai gaya ini di semua indikator", COPY_LOOK));
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        let mut look = cfg.look(self.id());
        match id {
            0 => cfg.gpu = AUTO.into(),
            1..SHAPE => {
                if let Some(gpu) = self.sampler.latest.lock().unwrap().gpus.get(id as usize - 1) {
                    cfg.gpu = gpu.name.clone();
                }
            }
            SHAPE..COLOR => look.shape = SHAPES[(id - SHAPE) as usize].0,
            COLOR..LABEL => look.color = COLORS[(id - COLOR) as usize].0.into(),
            LABEL => look.label = !look.label,
            CARD => look.card = !look.card,
            _ => {
                for other in LOOK_IDS {
                    cfg.looks.insert(other.into(), look.clone());
                }
            }
        }
        if look != cfg.look(self.id()) {
            cfg.looks.insert(self.id().into(), look);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_gpu_wins_and_auto_takes_the_highest() {
        let gpu = |name: &str, load, celsius| Reading { name: name.into(), load, celsius };
        let gpus = [gpu("A", 35.0, None), gpu("B", 80.0, Some(61.0))];
        assert_eq!(pick(&gpus, "A", |g| Some(g.load)), Some(35.0));
        assert_eq!(pick(&gpus, AUTO, |g| Some(g.load)), Some(80.0));
        // GPU A tidak punya sensor, jadi suhunya diambil dari yang punya.
        assert_eq!(pick(&gpus, "A", |g| g.celsius), Some(61.0));
        assert_eq!(pick(&[], AUTO, |g| Some(g.load)), None);
    }

    #[test]
    fn alert_needs_time_and_comes_only_once() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut alert = Alert::default();
        assert!(!alert.update(3.0, at(0)));
        assert!(!alert.update(-1.0, at(5)));
        assert!(!alert.update(3.0, at(8)));
        assert!(alert.update(3.0, at(18)));
        // Turun sedikit lalu naik lagi belum cukup untuk peringatan kedua.
        assert!(!alert.update(-1.0, at(19)));
        assert!(!alert.update(3.0, at(20)));
        assert!(!alert.update(3.0, at(40)));
        assert!(!alert.update(-6.0, at(41)));
        assert!(!alert.update(3.0, at(42)));
        assert!(alert.update(3.0, at(52)));
    }

    #[test]
    fn this_computer_answers_the_basic_sensors() {
        assert!(ram_percent().is_some_and(|v| (1.0..=100.0).contains(&v)));
        assert!(disk_percent("C").is_some_and(|v| (1.0..=100.0).contains(&v)));
        assert_eq!(disk_percent("?"), None);
        let mut previous = None;
        assert!(net_rate(&mut previous).is_none());
        assert!(net_rate(&mut previous).is_some_and(|(down, up)| down >= 0.0 && up >= 0.0));
    }
}
