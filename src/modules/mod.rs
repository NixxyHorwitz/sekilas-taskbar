//! Sistem modul. Satu fitur = satu tipe yang mengimplementasikan [`Module`].
//!
//! Menambah fitur baru:
//! 1. buat file di folder ini dan implementasikan [`Module`];
//! 2. daftarkan di [`all`].
//!
//! Modul otomatis muncul di menu, bisa digeser di taskbar, dan bisa dipakai di `config.toml`.
//! Semua method dipanggil di thread UI yang menempel ke taskbar, jadi tidak boleh
//! memblokir. Pekerjaan lambat (jaringan, WinRT, sensor) harus di thread sendiri, yang
//! memanggil `platform::wake()` saat datanya siap.

pub mod clock;
pub mod countdown;
pub mod drawer;
pub mod fan;
mod gpu;
pub mod media;
mod net;
pub mod pomodoro;
pub mod stats;
mod todo;
pub mod weather;

use crate::config::{Config, DRAWER, Look, Mode, TimerStyle};
use crate::cover::Cover;
use crate::popup::Panel;
use std::sync::Arc;

/// Seberapa rinci modul ditampilkan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Detail {
    Full,
    Compact,
    /// Sekecil mungkin tapi masih berguna.
    Mini,
}

/// Potongan tampilan yang bisa disusun modul, digambar berurutan dari kiri.
#[derive(Clone, Debug, PartialEq)]
pub enum Element {
    /// Indikator pemakaian. Bentuk dan warnanya mengikuti `look` pilihan pengguna.
    Gauge {
        label: String,
        value: String,
        /// Nilai terlebar yang mungkin, supaya lebar widget tidak berubah-ubah.
        widest: &'static str,
        /// 0.0 sampai 1.0.
        level: f32,
        /// Seberapa gawat nilainya, untuk warna otomatis. 0.0 sampai 1.0.
        heat: f32,
        /// Sampel lama ke baru. Hanya diisi untuk bentuk grafik.
        history: Vec<f32>,
        look: Look,
        /// Kotak kecil berisi label dan angka, apa pun bentuk pilihannya.
        tile: bool,
        action: u32,
    },
    /// Dua baris teks yang dipotong dengan elipsis.
    Text { title: String, subtitle: String, max_width: i32, action: u32 },
    /// Awal dari kartu lagu: sampulnya, ditambah latar dan garis progres untuk seluruh modul.
    Song {
        /// `None` di dalam berarti lagunya tidak punya sampul, jadi diganti ikon musik.
        cover: Option<Option<Arc<Cover>>>,
        /// 0.0 sampai 1.0, kalau pemutarnya melaporkan durasi.
        progress: Option<f32>,
        card: bool,
        playing: bool,
        action: u32,
    },
    /// Tombol ikon dari font Segoe Fluent Icons.
    Button { glyph: char, action: u32 },
    Timer(Timer),
    /// Ikon dengan angka kecil di pojoknya. Angkanya boleh kosong.
    Icon { glyph: char, badge: String, action: u32 },
    /// Kotak laci yang memperlihatkan ikon isinya.
    Folder { glyphs: Vec<char>, action: u32 },
    /// Ikon cuaca, dengan dua baris teks kalau `top` tidak kosong.
    Weather { sky: Sky, night: bool, top: String, bottom: String, action: u32 },
    /// Dua baris teks, dengan ikon kalau perlu. `widest` menahan lebarnya supaya tidak goyang.
    Info { glyph: Option<char>, top: String, bottom: String, widest: &'static str, action: u32 },
    /// Kipas yang berputar `speed` kali per detik di layar.
    Fan { label: String, value: String, widest: &'static str, speed: f32, look: Look, action: u32 },
}

/// Hitung mundur Pomodoro.
#[derive(Clone, Debug, PartialEq)]
pub struct Timer {
    pub style: TimerStyle,
    pub detail: Detail,
    pub glyph: char,
    pub hover_glyph: char,
    /// "24:10"
    pub time: String,
    /// Menit saja, untuk tampilan mini.
    pub short: String,
    pub phase: &'static str,
    /// Sisa waktu, 0.0 sampai 1.0.
    pub level: f32,
    pub rounds: u32,
    pub done: u32,
    pub running: bool,
    /// 0xRRGGBB.
    pub color: u32,
    pub action: u32,
}

impl Element {
    pub fn action(&self) -> u32 {
        match self {
            Self::Gauge { action, .. }
            | Self::Text { action, .. }
            | Self::Song { action, .. }
            | Self::Button { action, .. }
            | Self::Icon { action, .. }
            | Self::Folder { action, .. }
            | Self::Weather { action, .. }
            | Self::Info { action, .. }
            | Self::Fan { action, .. } => *action,
            Self::Timer(timer) => timer.action,
        }
    }

    /// Putaran per detik elemen yang bergerak terus walaupun datanya tidak berubah.
    pub fn spin(&self) -> Option<f32> {
        match self {
            Self::Fan { speed, .. } if *speed > 0.0 => Some(*speed),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
    Unknown,
}

pub struct Notice {
    pub title: String,
    pub body: String,
    /// Modul sudah membunyikan suaranya sendiri.
    pub silent: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum EntryKind {
    /// Bisa dicentang: sakelar, atau salah satu pilihan di kelompoknya.
    Check,
    /// Pilihan warna. `None` berarti otomatis.
    Color(Option<u32>),
    /// Tombol dengan ikon ini.
    Action(char),
}

impl EntryKind {
    pub fn is_action(self) -> bool {
        matches!(self, Self::Action(_))
    }
}

pub struct MenuEntry {
    /// Judul kelompok yang hanya boleh dipilih satu, atau kosong kalau berdiri sendiri.
    pub group: &'static str,
    pub label: String,
    pub id: u32,
    pub checked: bool,
    pub kind: EntryKind,
}

impl MenuEntry {
    pub fn new(group: &'static str, label: impl Into<String>, id: u32, checked: bool) -> Self {
        Self { group, label: label.into(), id, checked, kind: EntryKind::Check }
    }

    pub fn action(group: &'static str, glyph: char, label: impl Into<String>, id: u32) -> Self {
        Self { group, label: label.into(), id, checked: false, kind: EntryKind::Action(glyph) }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Clicked {
    Done,
    /// Buka atau tutup pop-up modul di atas taskbar.
    OpenPopup,
    /// Buka halaman modul ini di jendela pengaturan.
    OpenSettings,
}

pub trait Module {
    /// Nama di `config.toml`.
    fn id(&self) -> &'static str;
    /// Nama di menu.
    fn name(&self) -> &'static str;
    /// Tampilan saat ini. Kosong berarti modul disembunyikan sementara.
    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element>;
    /// Sedang tidak ada yang penting, jadi dalam mode otomatis cukup tampil ringkas.
    fn resting(&self, _cfg: &Config) -> bool {
        false
    }
    /// Satu baris tentang apa yang sedang berjalan, untuk ditampilkan laci yang menyimpannya.
    fn headline(&self, _cfg: &Config) -> Option<String> {
        None
    }
    /// Dipanggil sekitar dua kali per detik, juga saat modul tidak tampil.
    fn tick(&mut self, _cfg: &Config) -> Option<Notice> {
        None
    }
    fn click(&mut self, action: u32, cfg: &Config) -> Clicked;
    /// Isi menu klik kanan khusus modul ini. Entri segrup harus berurutan.
    fn menu(&self, _cfg: &Config) -> Vec<MenuEntry> {
        Vec::new()
    }
    fn menu_click(&mut self, _id: u32, _cfg: &mut Config) {}
    /// Isi pop-up baru, untuk modul yang membalas klik dengan [`Clicked::OpenPopup`].
    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        None
    }
    /// Apakah pop-up terbuka cukup dengan mengarahkan mouse ke bagian `action`.
    fn popup_on_hover(&self, _action: u32, _cfg: &Config) -> bool {
        false
    }
}

/// Tampilan satu modul pada tingkat tertentu.
pub fn view(modules: &[Box<dyn Module>], index: usize, cfg: &Config, detail: Detail) -> Vec<Element> {
    let module = &modules[index];
    if module.id() == DRAWER { drawer::view(modules, cfg, detail) } else { module.view(cfg, detail) }
}

/// Semua tingkat tampilan yang boleh dipakai modul di taskbar, dari yang paling rinci.
/// Kosong kalau modul itu tidak punya tempat sendiri di taskbar.
pub fn levels(modules: &[Box<dyn Module>], index: usize, cfg: &Config) -> Vec<Vec<Element>> {
    use Detail::*;
    let module = &modules[index];
    if !cfg.on_bar(module.id()) {
        return Vec::new();
    }
    let details: &[Detail] = match cfg.display(module.id()).mode {
        Mode::Auto if module.resting(cfg) => &[Compact, Mini],
        Mode::Auto => &[Full, Compact, Mini],
        Mode::Full => &[Full],
        Mode::Compact => &[Compact],
        Mode::Mini => &[Mini],
    };
    details.iter().map(|&detail| view(modules, index, cfg, detail)).filter(|elements| !elements.is_empty()).collect()
}

/// Ikon tiap modul dari font Segoe Fluent Icons.
pub fn glyph(id: &str) -> char {
    match id {
        DRAWER => '\u{E8B7}',
        "weather" => '\u{E706}',
        "media" => '\u{EC4F}',
        "todo" => '\u{E9D5}',
        "pomodoro" => '\u{E916}',
        "cpu" => '\u{E950}',
        "ram" => '\u{EEA0}',
        "gpu" => '\u{E7F4}',
        "gpu_temp" => '\u{E9CA}',
        "fan" => '\u{EC4A}',
        "net" => '\u{E701}',
        "disk" => '\u{EDA2}',
        "battery" => '\u{E83F}',
        "clock" => '\u{E774}',
        "countdown" => '\u{E787}',
        _ => '\u{E80F}',
    }
}

/// Id semua modul, dengan urutan yang sama dengan [`all`].
pub const IDS: [&str; 15] = [
    DRAWER, "weather", "media", "todo", "pomodoro", "cpu", "ram", "gpu", "gpu_temp", "fan", "net", "disk", "battery",
    "clock", "countdown",
];

pub fn all(cfg: &Config) -> Vec<Box<dyn Module>> {
    let sampler = stats::Sampler::start(cfg);
    vec![
        Box::new(drawer::Drawer),
        Box::new(weather::Weather::default()),
        Box::new(media::Media::default()),
        Box::new(todo::Todo::default()),
        Box::new(pomodoro::Pomodoro::default()),
        Box::new(stats::Stat::new(stats::Kind::Cpu, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Ram, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Gpu, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::GpuTemp, sampler.clone())),
        Box::new(fan::Fan::new(sampler.clone())),
        Box::new(net::Net::new(sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Disk, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Battery, sampler)),
        Box::new(clock::Clock::default()),
        Box::new(countdown::Countdown),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_match_the_modules() {
        let modules = all(&Config { modules: Vec::new(), ..Config::default() });
        assert_eq!(modules.iter().map(|m| m.id()).collect::<Vec<_>>(), IDS);
    }

    #[test]
    fn every_module_gets_narrower_with_less_detail() {
        let mut cfg = Config { modules: IDS.map(String::from).to_vec(), ..Config::default() };
        cfg.countdown.date = "2027-06-01".into();
        let modules = all(&Config { modules: Vec::new(), ..Config::default() });
        let theme = crate::render::Theme::new(96, false);
        for (index, id) in IDS.into_iter().enumerate() {
            let widths = [Detail::Full, Detail::Compact, Detail::Mini]
                .map(|detail| theme.widths(&view(&modules, index, &cfg, detail), 1.0).ideal);
            // Modul lagu kosong selama tidak ada yang diputar, dan laptop tanpa baterai ada juga.
            if widths[0] == 0 {
                continue;
            }
            // Nama kota yang pendek bisa sama lebarnya di dua tingkat terakhir.
            assert!(widths[0] > widths[1] && widths[1] >= widths[2] && widths[2] <= 48, "{id}: {widths:?}");
        }
    }
}
