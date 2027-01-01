//! CPU, RAM, GPU, suhu GPU, disk, dan baterai. Dibaca di satu thread latar yang dipakai bersama.

use super::fan::{FanSensor, Fans};
use super::gpu::{Gpus, Reading};
use super::details::{Details, Probe};
use super::{Clicked, Detail, Element, EntryKind, MenuEntry, Module, Notice, Style};
use crate::config::{Config, Look, Shape, parse_color};
use crate::marks::SAMPLES;
use crate::platform;
use crate::popup::Panel;
use crate::popup::system::SystemPanel;
use crate::render::HISTORY;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfEntry2, GetIfTable2, MIB_IF_ROW2, MIB_IF_TABLE2};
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
    pub serial: u32,
    pub cpu: Option<f32>,
    pub ram: Option<f32>,
    pub gpus: Vec<Reading>,
    pub disk: Option<f32>,
    pub battery: Option<Battery>,
    /// Byte per detik, turun lalu naik.
    pub net: Option<(f64, f64)>,
    pub fans: Option<Fans>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: f32,
    pub charging: bool,
    /// Sisa waktu dalam detik, kalau Windows sudah bisa memperkirakannya.
    pub left: Option<u32>,
}

/// Modul yang sumber datanya perlu dibuka. Urutannya menentukan bit di `Sampler::wanted`.
const SOURCES: [&str; 7] = ["cpu", "gpu", "gpu_temp", "disk", "battery", "net", "fan"];

/// Jeda baca selama taskbar tertutup game atau laptop terkunci. Peringatan tetap berjalan.
const UNSEEN_PAUSE: Duration = Duration::from_secs(4);
/// Lama pop-up statistik dianggap masih terbuka sejak terakhir meminta rincian.
const WATCHED_FOR: Duration = Duration::from_secs(4);
/// Pembacaan yang disimpan untuk grafik.
pub const TRAIL: usize = 60;

pub struct Sampler {
    pub latest: Mutex<Arc<Snapshot>>,
    /// Pembacaan terakhir, dari yang terlama.
    trail: Mutex<VecDeque<Arc<Snapshot>>>,
    /// Rincian untuk pop-up. Hanya dibaca selama pop-upnya terbuka.
    pub details: Mutex<Option<Arc<Details>>>,
    watched: Mutex<Option<Instant>>,
    thread: OnceLock<Thread>,
    refresh_ms: AtomicU32,
    /// Jeda selama laptop perlu dihemat.
    saver_ms: AtomicU32,
    wanted: AtomicU32,
    drive: Mutex<String>,
}

impl Sampler {
    pub fn start(cfg: &Config) -> Arc<Self> {
        let sampler = Arc::new(Self {
            latest: Mutex::default(),
            trail: Mutex::default(),
            details: Mutex::default(),
            watched: Mutex::default(),
            thread: OnceLock::new(),
            refresh_ms: AtomicU32::new(0),
            saver_ms: AtomicU32::new(0),
            wanted: AtomicU32::new(0),
            drive: Mutex::default(),
        });
        sampler.configure(cfg);
        let worker = sampler.clone();
        let handle = std::thread::spawn(move || worker.run());
        let _ = sampler.thread.set(handle.thread().clone());
        sampler
    }

    /// Dipanggil berkala oleh pop-up yang butuh rincian.
    pub fn watch(&self) {
        let before = self.watched.lock().unwrap().replace(Instant::now());
        if before.is_none_or(|t| t.elapsed() > WATCHED_FOR)
            && let Some(thread) = self.thread.get()
        {
            thread.unpark();
        }
    }

    /// Nilai yang sama dari beberapa pembacaan terakhir, dari yang terlama.
    pub fn history<T>(&self, count: usize, field: impl Fn(&Snapshot) -> Option<T>) -> Vec<T> {
        let trail = self.trail.lock().unwrap();
        trail.iter().skip(trail.len().saturating_sub(count)).filter_map(|s| field(s)).collect()
    }

    fn configure(&self, cfg: &Config) {
        self.refresh_ms.store(cfg.refresh_ms, Relaxed);
        self.saver_ms.store(cfg.saver.refresh_ms, Relaxed);
        // Penjaga laptop ikut membaca prosesor, dan suhu GPU kalau GPU-nya memang sudah dibaca.
        let guarded = |id: &str| cfg.runs("guard") && (id == "cpu" || id == "gpu_temp" && cfg.runs("gpu"));
        let wanted = SOURCES.iter().zip(0..).map(|(id, bit)| u32::from(cfg.runs(id) || guarded(id)) << bit).sum();
        self.wanted.store(wanted, Relaxed);
        let mut drive = self.drive.lock().unwrap();
        if *drive != cfg.disk.drive {
            drive.clone_from(&cfg.disk.drive);
        }
    }

    fn run(&self) {
        // Sumber hanya dibuka kalau modulnya dipakai.
        let (mut cpu, mut gpus, mut fan_sensor) = (None, None, None);
        let (mut traffic, mut fans) = (Traffic::default(), None);
        let mut serial = 0;
        let mut probe: Option<Probe> = None;
        loop {
            serial += 1;
            let wanted = self.wanted.load(Relaxed);
            let want = |id: &str| SOURCES.iter().zip(0..).any(|(s, bit)| *s == id && wanted >> bit & 1 == 1);
            let (want_gpu, want_temp) = (want("gpu"), want("gpu_temp"));
            let mut refresh = self.refresh_ms.load(Relaxed);
            if platform::lean() {
                refresh = refresh.max(self.saver_ms.load(Relaxed));
            }
            let watched = self.watched.lock().unwrap().is_some_and(|t| t.elapsed() < WATCHED_FOR);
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
                    gpus.get_or_insert_with(Gpus::open).as_mut().map_or(Vec::new(), |g| g.read(want_temp || watched, watched))
                } else {
                    Vec::new()
                },
                disk: if want("disk") { disk_percent(&self.drive.lock().unwrap().clone()) } else { None },
                battery: if want("battery") { battery() } else { None },
                net: if want("net") { traffic.read() } else { None },
                fans,
            };
            let snapshot = Arc::new(snapshot);
            *self.latest.lock().unwrap() = snapshot.clone();
            {
                let mut trail = self.trail.lock().unwrap();
                trail.push_back(snapshot);
                if trail.len() > TRAIL {
                    trail.pop_front();
                }
            }
            let mut pause = Duration::from_millis(refresh.into());
            if platform::unseen() {
                pause = pause.max(UNSEEN_PAUSE);
            }
            if watched {
                // Beban dihitung dari selisih, jadi pembacaan kedua disegerakan.
                if probe.is_none() {
                    pause = Duration::from_millis(350);
                }
                let read = probe.get_or_insert_with(Probe::open).read();
                *self.details.lock().unwrap() = Some(Arc::new(read));
                pause = pause.min(Duration::from_millis(1500));
            } else if probe.take().is_some() {
                *self.details.lock().unwrap() = None;
            }
            // Di luar pop-up, angkanya cukup diambil denyut berikutnya, jadi taskbar tidak dibangunkan
            // dua kali untuk hal yang sama.
            if watched {
                platform::wake();
            }
            std::thread::park_timeout(pause);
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

/// Semua drive tetap dan persentase terpakainya.
pub fn drives_in_use() -> Vec<(String, f32)> {
    drives().into_iter().filter_map(|d| disk_percent(&d).map(|used| (d, used))).collect()
}

/// `None` berarti komputer ini tidak punya baterai.
fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    (status.BatteryLifePercent <= 100)
        .then(|| Battery {
            percent: status.BatteryLifePercent.into(),
            charging: status.ACLineStatus == 1,
            left: Some(status.BatteryLifeTime).filter(|&s| s != u32::MAX),
        })
}

/// Kecepatan internet dari penghitung semua kartu jaringan fisik.
#[derive(Default)]
pub struct Traffic {
    /// Kartu yang sedang tersambung. Daftar lengkapnya mahal, jadi tidak dicari tiap kali.
    cards: Vec<u32>,
    reads: u32,
    previous: Option<(Instant, u64, u64)>,
}

/// Kartu jaringan dicari lagi tiap sekian pembacaan.
const FIND_CARDS_EVERY: u32 = 10;

impl Traffic {
    fn read(&mut self) -> Option<(f64, f64)> {
        let (seconds, down, up) = self.moved()?;
        Some((down as f64 / seconds, up as f64 / seconds))
    }

    /// Detik sejak pembacaan sebelumnya, dan byte yang turun dan naik selama itu.
    pub fn moved(&mut self) -> Option<(f64, u64, u64)> {
        let known = (self.reads % FIND_CARDS_EVERY != 0).then(|| card_totals(&self.cards)).flatten();
        self.reads = self.reads.wrapping_add(1);
        let (down, up) = match known {
            Some(totals) => totals,
            None => {
                let cards = connected_cards()?;
                // Jumlah dari kartu yang berbeda tidak bisa dibandingkan.
                if cards != self.cards {
                    self.previous = None;
                    self.cards = cards;
                }
                card_totals(&self.cards)?
            }
        };
        let now = Instant::now();
        let (then, old_down, old_up) = self.previous.replace((now, down, up))?;
        let seconds = now.duration_since(then).as_secs_f64().max(0.001);
        // Penghitung bisa mundur saat kartu jaringan dimatikan.
        Some((seconds, down.saturating_sub(old_down), up.saturating_sub(old_up)))
    }
}

/// Jumlah byte turun dan naik. `None` kalau salah satu kartunya sudah terputus.
fn card_totals(cards: &[u32]) -> Option<(u64, u64)> {
    cards.iter().try_fold((0, 0), |(down, up), &index| {
        let mut row = MIB_IF_ROW2 { InterfaceIndex: index, ..Default::default() };
        unsafe { GetIfEntry2(&mut row) }.ok().ok()?;
        (row.OperStatus == IfOperStatusUp).then_some((down + row.InOctets, up + row.OutOctets))
    })
}

fn connected_cards() -> Option<Vec<u32>> {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Bit pertama menandai perangkat keras. Adapter VPN dan virtual akan terhitung dobel.
        let real = |row: &&MIB_IF_ROW2| row.InterfaceAndOperStatusFlags._bitfield & 1 == 1 && row.OperStatus == IfOperStatusUp;
        let cards = rows.iter().filter(real).map(|row| row.InterfaceIndex).collect();
        FreeMibTable(table.cast());
        Some(cards)
    }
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
const COLOR: u32 = 200;
const LABEL: u32 = 400;
const CARD: u32 = 401;
const COPY_LOOK: u32 = 402;
const OPEN_WINDOWS: u32 = 403;

/// Bentuk indikator dan kunci gayanya di [`STYLES`], dengan urutan yang sama.
const SHAPES: [Shape; 9] = [
    Shape::Bar, Shape::Ring, Shape::Arc, Shape::Line, Shape::Segments, Shape::Graph, Shape::Area, Shape::Fill, Shape::Text,
];
pub const STYLES: &[Style] = &[
    ("batang", "Batang tegak"),
    ("cincin", "Cincin"),
    ("speedometer", "Speedometer"),
    ("garis", "Garis mendatar"),
    ("lampu", "Lampu indikator"),
    ("grafik", "Grafik batang"),
    ("gelombang", "Grafik mulus"),
    ("tangki", "Kotak terisi"),
    ("angka", "Angka saja"),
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
    serial: u32,
    alert: Alert,
}

impl Stat {
    pub fn new(kind: Kind, sampler: Arc<Sampler>) -> Self {
        Self { kind, sampler, serial: 0, alert: Alert::default() }
    }

    fn value(&self, snapshot: &Snapshot, cfg: &Config) -> Option<f32> {
        value(self.kind, snapshot, cfg)
    }
}

/// Satu angka statistik yang siap ditampilkan.
pub struct Readout {
    pub label: String,
    pub value: Option<f32>,
    pub unit: &'static str,
    /// Seberapa gawat, 0.0 sampai 1.0.
    pub heat: f32,
}

pub fn readout(kind: Kind, snapshot: &Snapshot, cfg: &Config) -> Readout {
    let value = value(kind, snapshot, cfg);
    let level = value.unwrap_or(0.0) / 100.0;
    let (label, heat) = match kind {
        // Untuk baterai, yang gawat justru saat hampir habis.
        Kind::Battery if snapshot.battery.is_some_and(|b| b.charging) => ("Cas".into(), 0.0),
        Kind::Battery => ("Baterai".into(), if level <= 0.15 { 1.0 } else if level <= 0.3 { 0.8 } else { 0.0 }),
        Kind::Disk => (format!("{}:", cfg.disk.drive), level),
        _ => (["CPU", "RAM", "GPU", "Suhu"][kind as usize].into(), level),
    };
    Readout { label, value, unit: if kind == Kind::GpuTemp { "°C" } else { "%" }, heat }
}

/// Nilai yang ditampilkan, sudah dibulatkan supaya widget hanya digambar saat angkanya berubah.
fn value(kind: Kind, snapshot: &Snapshot, cfg: &Config) -> Option<f32> {
        let value = match kind {
            Kind::Cpu => snapshot.cpu,
            Kind::Ram => snapshot.ram,
            Kind::Gpu => pick(&snapshot.gpus, &cfg.gpu, |g| Some(g.load)),
            Kind::GpuTemp => pick(&snapshot.gpus, &cfg.gpu, |g| g.celsius),
            Kind::Disk => snapshot.disk,
            Kind::Battery => snapshot.battery.map(|b| b.percent),
        };
        value.map(f32::round)
}

#[derive(Default)]
pub struct Alert {
    since: Option<Instant>,
    sent: bool,
}

impl Alert {
    /// `excess` adalah seberapa jauh nilai melewati batas; negatif berarti masih aman.
    fn update(&mut self, excess: f32, now: Instant) -> bool {
        self.lasting(excess, ALERT_AFTER, now)
    }

    /// Sudah berapa lama batasnya terlewati tanpa putus.
    pub fn lasted(&self, now: Instant) -> Option<Duration> {
        self.since.map(|since| now.duration_since(since))
    }

    /// Seperti `update`, dengan lama tunggu sendiri.
    pub fn lasting(&mut self, excess: f32, after: Duration, now: Instant) -> bool {
        if excess < 0.0 {
            self.since = None;
            self.sent &= excess > -ALERT_REARM;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        let due = !self.sent && now.duration_since(since) >= after;
        self.sent |= due;
        due
    }
}

/// Nilai GPU pilihan pengguna, atau yang tertinggi kalau tidak ada.
pub fn pick(gpus: &[Reading], wanted: &str, field: impl Fn(&Reading) -> Option<f32>) -> Option<f32> {
    gpus.iter()
        .find(|g| &*g.name == wanted)
        .and_then(&field)
        .or_else(|| gpus.iter().filter_map(&field).reduce(f32::max))
}

/// Menyempitkan sebuah indikator tanpa menghilangkan ciri gayanya. Mengembalikan apakah label
/// dan angkanya ditumpuk jadi satu kotak, dan apakah satuannya dibuang.
pub fn shrink(look: &mut Look, detail: Detail) -> (bool, bool) {
    let mini = detail == Detail::Mini;
    if detail == Detail::Full {
        return (false, false);
    }
    // Labelnya selalu ada supaya jelas ini indikator apa.
    (look.label, look.card) = (true, false);
    match look.shape {
        Shape::Ring | Shape::Arc => (true, true),
        Shape::Fill => (false, true),
        Shape::Line => (true, mini),
        Shape::Text => (mini, mini),
        Shape::Graph | Shape::Area if !mini => {
            look.shape = Shape::Bar;
            (false, false)
        }
        _ => (mini, true),
    }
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
        let Readout { label, value, unit, heat } = readout(self.kind, &snapshot, cfg);
        if self.kind == Kind::Battery && value.is_none() && snapshot.serial > 0 {
            return Vec::new();
        }
        let level = value.unwrap_or(0.0) / 100.0;
        let mut look = cfg.look(self.id());
        let (tile, short) = shrink(&mut look, detail);
        let unit = if short { "" } else { unit };
        let samples = match look.shape {
            Shape::Graph if !tile => HISTORY,
            Shape::Area if !tile => SAMPLES,
            _ => 0,
        };
        vec![Element::Gauge {
            label,
            value: value.map_or("–".into(), |v| format!("{v:.0}{unit}")),
            widest: if short { "100" } else { "100%" },
            level,
            heat,
            history: self.sampler.history(samples, |s| self.value(s, cfg).map(|v| v / 100.0)),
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
            let limit = cfg.alerts.get(self.id()).filter(|_| cfg.runs(self.id())).map(|&l| l as f32);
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
        }
        notice
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenPopup
    }

    fn popup(&self, cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(SystemPanel::new(self.sampler.clone(), Some(self.id()), cfg)))
    }

    fn rank(&self, _cfg: &Config) -> u8 {
        match battery().filter(|_| self.kind == Kind::Battery) {
            Some(Battery { percent, charging: false, .. }) if percent <= 20.0 => 90,
            Some(Battery { charging: true, percent, .. }) if percent < 99.0 => 12,
            _ => 0,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn style(&self, cfg: &Config) -> &'static str {
        let shape = cfg.look(self.id()).shape;
        STYLES[SHAPES.iter().position(|s| *s == shape).unwrap_or(0)].0
    }

    fn set_style(&self, key: &str, cfg: &mut Config) {
        if let Some(at) = STYLES.iter().position(|s| s.0 == key) {
            let mut look = cfg.look(self.id());
            look.shape = SHAPES[at];
            cfg.looks.insert(self.id().into(), look);
        }
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        let look = cfg.look(self.id());
        let mut items = Vec::new();
        if matches!(self.kind, Kind::Gpu | Kind::GpuTemp) {
            let gpus = &self.sampler.latest.lock().unwrap().gpus;
            let known = gpus.iter().any(|g| *g.name == *cfg.gpu);
            let group = "GPU yang dipantau";
            items.push(MenuEntry::new(group, "Tersibuk (otomatis)", 0, !known));
            for (gpu, id) in gpus.iter().zip(1..) {
                items.push(MenuEntry::new(group, &*gpu.name, id, *gpu.name == *cfg.gpu));
            }
        }
        for ((color, name), id) in COLORS.into_iter().zip(COLOR..) {
            let entry = MenuEntry::new("Warna", name, id, look.color.eq_ignore_ascii_case(color));
            items.push(MenuEntry { kind: EntryKind::Color(parse_color(color)), ..entry });
        }
        items.push(MenuEntry::new("", "Tampilkan label", LABEL, look.label));
        items.push(MenuEntry::new("", "Latar kartu", CARD, look.card));
        items.push(MenuEntry::action("", '\u{E8C8}', "Samakan semua", COPY_LOOK));
        items.push(match self.kind {
            Kind::Disk => MenuEntry::action("", '\u{E8B7}', "Setelan disk", OPEN_WINDOWS),
            Kind::Battery => MenuEntry::action("", '\u{E83F}', "Setelan daya", OPEN_WINDOWS),
            _ => MenuEntry::action("", '\u{E9D9}', "Task Manager", OPEN_WINDOWS),
        });
        items
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        let mut look = cfg.look(self.id());
        match id {
            0 => cfg.gpu = AUTO.into(),
            1..COLOR => {
                if let Some(gpu) = self.sampler.latest.lock().unwrap().gpus.get(id as usize - 1) {
                    cfg.gpu = gpu.name.to_string();
                }
            }
            COLOR..LABEL => look.color = COLORS[(id - COLOR) as usize].0.into(),
            LABEL => look.label = !look.label,
            CARD => look.card = !look.card,
            OPEN_WINDOWS => match self.kind {
                Kind::Disk => platform::open("ms-settings:storagesense", ""),
                Kind::Battery => platform::open("ms-settings:powersleep", ""),
                _ => platform::open("taskmgr.exe", ""),
            },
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
        let gpu = |name: &str, load, celsius| Reading { name: name.into(), load, celsius, memory: None };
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

    /// Lama tiap pembacaan: `cargo test --release sensor_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn sensor_costs() {
        fn time<T>(name: &str, mut read: impl FnMut() -> T) {
            let rounds = 20;
            let mut worst = Duration::ZERO;
            let mut total = Duration::ZERO;
            for _ in 0..rounds {
                std::thread::sleep(Duration::from_millis(100));
                let start = Instant::now();
                read();
                let took = start.elapsed();
                (total, worst) = (total + took, worst.max(took));
            }
            println!("{name}: {:.3} ms, terlama {:.3} ms", total.as_secs_f64() * 1000.0 / f64::from(rounds), worst.as_secs_f64() * 1000.0);
        }
        let cpu = CpuCounter::open().unwrap();
        time("cpu", || cpu.read());
        time("ram", ram_percent);
        time("disk", || disk_percent("C"));
        time("baterai", battery);
        let mut traffic = Traffic::default();
        time("internet", || traffic.read());
        let mut gpus = Gpus::open().unwrap();
        gpus.costs();
        time("gpu", || gpus.read(false, false));
        time("gpu dan suhu", || gpus.read(true, false));
    }

    #[test]
    fn this_computer_answers_the_basic_sensors() {
        assert!(ram_percent().is_some_and(|v| (1.0..=100.0).contains(&v)));
        assert!(disk_percent("C").is_some_and(|v| (1.0..=100.0).contains(&v)));
        assert_eq!(disk_percent("?"), None);
        let mut traffic = Traffic::default();
        assert!(traffic.read().is_none());
        assert!(traffic.read().is_some_and(|(down, up)| down >= 0.0 && up >= 0.0));
    }
}
