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

pub mod actions;
pub mod audio;
pub mod calendar;
pub mod clipboard;
pub mod clock;
pub mod countdown;
pub mod details;
pub mod drawer;
pub mod fan;
mod gpu;
pub mod guard;
pub mod media;
pub mod net;
pub mod pomodoro;
pub mod prayer;
pub mod privacy;
pub mod quake;
pub mod shelf;
pub mod smart;
pub mod stats;
pub mod stopwatch;
pub mod system;
mod todo;
pub mod weather;
pub mod work;

use crate::clips::Recorder;
use crate::config::{Config, DRAWER, Look, Mode, SYSTEM, TimerStyle, is_drawer};
use crate::cover::Cover;
use crate::desk::Desk;
use crate::popup::Panel;
use crate::shelf::Shelf;
use crate::widget::FRAME_MS;
use std::sync::Arc;
use std::time::Instant;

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
    /// Sebaris lirik. Yang panjang mengambil kedua baris, yang pendek ditemani `below`.
    Lyric { line: String, below: String, max_width: i32, action: u32 },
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
    /// Tombol ikon dari font Segoe Fluent Icons. Kalau `on` mati, tombolnya redup.
    Button { glyph: char, on: bool, action: u32 },
    Timer(Timer),
    Icon { glyph: char, action: u32 },
    /// Gambar kecil yang mendampingi teks.
    Mark { mark: Mark, action: u32 },
    /// Satu nilai dengan huruf besar.
    Big { text: String, widest: &'static str, action: u32 },
    /// Label dan nilai dalam dua baris, mengisi kolom demi kolom.
    Table { cells: Vec<Cell>, action: u32 },
    /// Latar untuk seluruh modul, tanpa lebar sendiri. `None` berarti kartu netral.
    Back { tint: Option<(u32, u32)> },
    /// Kotak laci yang memperlihatkan ikon isinya.
    Folder { glyphs: Vec<char>, action: u32 },
    /// Ikon cuaca, dengan dua baris teks kalau `top` tidak kosong.
    Weather { sky: Sky, night: bool, moves: bool, top: String, bottom: String, action: u32 },
    /// Dua baris teks, dengan ikon kalau perlu. `widest` menahan lebarnya supaya tidak goyang.
    Info { glyph: Option<char>, top: String, bottom: String, widest: &'static str, action: u32 },
    /// Kipas yang berputar `speed` kali per detik di layar.
    Fan { label: String, value: String, widest: &'static str, speed: f32, look: Look, action: u32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub label: String,
    pub value: String,
    pub widest: &'static str,
    /// Seberapa gawat nilainya, 0.0 sampai 1.0.
    pub heat: f32,
}

/// Warna 0xRRGGBB, atau `None` untuk warna aksen.
type Tint = Option<u32>;

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// Cincin progres dengan teks atau ikon di tengahnya.
    Ring { level: f32, text: String, glyph: Option<char>, color: Tint },
    /// Beberapa cincin bertumpuk, dari yang terluar: isi dan warnanya.
    Rings(Vec<(f32, u32)>),
    /// Lingkaran tugas yang bisa dicentang.
    Check,
    /// Jam jarum.
    Dial { hour: u16, minute: u16 },
    /// Lembar kalender sobek.
    Page { head: String, number: String, color: u32 },
    /// Ikon di kotak berwarna.
    Badge { glyph: char, color: Tint },
    /// Kartu angka seperti jam stasiun.
    Flip(Vec<String>),
    /// Titik sebanyak semua tugas, terisi untuk yang sudah selesai.
    Dots { done: usize, total: usize },
    /// Kertas tempel dengan angka.
    Note(String),
    /// Batang yang bergerak selama lagunya berjalan.
    Equalizer { playing: bool },
    /// Sampul bundar seperti piringan hitam, dikelilingi progres lagu.
    Disc { cover: Option<Arc<Cover>>, progress: Option<f32>, playing: bool },
    /// Dua batang tegak: turun dan naik.
    Meter([f32; 2]),
    /// Grafik mulus. Sampel lama ke baru, 0.0 sampai 1.0.
    Graph { history: Vec<f32>, color: Tint },
    /// Garis mendatar yang terisi.
    Slider { level: f32, on: bool },
}

/// Aksi yang tidak melakukan apa-apa, misalnya untuk tombol yang sedang tidak berlaku.
pub const NOTHING: u32 = 9_998;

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
            | Self::Lyric { action, .. }
            | Self::Song { action, .. }
            | Self::Button { action, .. }
            | Self::Icon { action, .. }
            | Self::Mark { action, .. }
            | Self::Big { action, .. }
            | Self::Table { action, .. }
            | Self::Folder { action, .. }
            | Self::Weather { action, .. }
            | Self::Info { action, .. }
            | Self::Fan { action, .. } => *action,
            Self::Timer(timer) => timer.action,
            Self::Back { .. } => NOTHING,
        }
    }

    /// `action` milik satu tombol ikon saja, bukan bagian dari kelompok yang lebih lebar.
    pub fn is_key(elements: &[Element], action: u32) -> bool {
        let mut same = elements.iter().filter(|e| e.action() == action && action != NOTHING);
        matches!(same.next(), Some(Self::Button { .. } | Self::Icon { .. })) && same.next().is_none()
    }

    /// Teks yang lebarnya boleh menyesuaikan ruang.
    pub fn stretches(&self) -> bool {
        matches!(self, Self::Text { .. } | Self::Lyric { .. })
    }

    /// Jeda antar gambar dalam milidetik, untuk yang bergerak terus walaupun datanya tidak berubah.
    pub fn pace(&self) -> Option<u32> {
        match self {
            Self::Fan { .. } => self.spin().map(|_| FRAME_MS),
            // Batang lagu cukup digambar beberapa kali per detik.
            Self::Mark { mark: Mark::Equalizer { playing: true }, .. } => Some(110),
            Self::Weather { sky: Sky::Unknown, .. } => None,
            Self::Weather { sky: Sky::Drizzle | Sky::Rain | Sky::Snow | Sky::Storm, moves: true, .. } => Some(90),
            Self::Weather { moves: true, .. } => Some(160),
            _ => None,
        }
    }

    /// Angka di kartu jam lipat, yang dianimasikan saat berganti.
    pub fn cards(&self) -> Option<Vec<String>> {
        match self {
            Self::Mark { mark: Mark::Flip(cards), .. } => Some(cards.clone()),
            Self::Timer(t) if t.style == TimerStyle::Flip => Some(match (t.detail, t.time.split_once(':')) {
                (Detail::Mini, _) => vec![t.short.clone()],
                (_, Some((minutes, seconds))) => vec![minutes.into(), seconds.into()],
                _ => vec![t.time.clone(), String::new()],
            }),
            _ => None,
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

/// Kunci gaya dan namanya.
pub type Style = (&'static str, &'static str);

/// Gaya untuk modul yang isinya satu nilai dan satu keterangan.
pub const TEXT_STYLES: &[Style] = &[("ikon", "Ikon"), ("lencana", "Lencana"), ("kartu", "Kartu"), ("besar", "Angka besar")];

/// Bahan untuk [`compose`].
pub struct Reading<'a> {
    pub glyph: char,
    pub color: Option<u32>,
    pub value: &'a str,
    /// Nilai sependek mungkin untuk tampilan mini, kalau `value` terlalu panjang.
    pub short: &'a str,
    pub widest: &'static str,
    pub caption: &'a str,
    pub action: u32,
}

/// Menyusun satu nilai dan keterangannya menurut salah satu [`TEXT_STYLES`].
pub fn compose(style: &str, detail: Detail, r: Reading) -> Vec<Element> {
    let Reading { glyph, color, value, short, widest, caption, action } = r;
    let info = |glyph, top: &str, bottom: &str| Element::Info { glyph, top: top.into(), bottom: bottom.into(), widest, action };
    let badge = || Element::Mark { mark: Mark::Badge { glyph, color }, action };
    let mini = || Element::Info { glyph: None, top: short.into(), bottom: String::new(), widest: "", action };
    match (style, detail) {
        ("lencana", Detail::Full) => vec![badge(), info(None, value, caption)],
        ("lencana", Detail::Compact) => vec![badge(), info(None, value, "")],
        ("lencana", Detail::Mini) => vec![badge()],
        ("kartu", Detail::Full) => vec![Element::Back { tint: None }, info(Some(glyph), value, caption)],
        ("kartu", Detail::Compact) => vec![Element::Back { tint: None }, info(None, value, caption)],
        ("kartu", Detail::Mini) => vec![Element::Back { tint: None }, mini()],
        ("besar", Detail::Full) => vec![Element::Big { text: value.into(), widest, action }, info_plain(caption, action)],
        ("besar", Detail::Compact) => vec![Element::Big { text: value.into(), widest, action }],
        (_, Detail::Full) => vec![info(Some(glyph), value, caption)],
        (_, Detail::Compact) => vec![info(None, value, caption)],
        (_, Detail::Mini) => vec![mini()],
    }
}

fn info_plain(text: &str, action: u32) -> Element {
    let (top, bottom) = text.split_once(" · ").unwrap_or((text, ""));
    Element::Info { glyph: None, top: top.into(), bottom: bottom.into(), widest: "", action }
}

pub trait Module {
    /// Nama di `config.toml`.
    fn id(&self) -> &'static str;
    /// Nama di menu.
    fn name(&self) -> &'static str;
    /// Tampilan saat ini. Kosong berarti modul disembunyikan sementara.
    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element>;
    /// Tampilan contoh, untuk pratinjau selama [`Module::view`] masih kosong.
    fn example(&self, _cfg: &Config, _detail: Detail) -> Vec<Element> {
        Vec::new()
    }
    /// Sedang tidak ada yang penting, jadi dalam mode otomatis cukup tampil ringkas.
    fn resting(&self, _cfg: &Config) -> bool {
        false
    }
    /// Seberapa penting isinya sekarang, dari 0 sampai 100, untuk Modul Pintar. 0 berarti tidak perlu
    /// ditampilkan, dan mulai [`smart::URGENT`] berarti mendesak.
    fn rank(&self, _cfg: &Config) -> u8 {
        0
    }
    /// Modul lain yang sedang diwakili modul ini.
    fn stands_for(&self) -> Option<&'static str> {
        None
    }
    /// Menerima nilai semua modul, dari yang paling penting.
    fn consider(&mut self, _ranks: Vec<(&'static str, u8)>, _now: Instant) {}
    /// Satu baris tentang apa yang sedang berjalan, untuk ditampilkan laci yang menyimpannya.
    fn headline(&self, _cfg: &Config) -> Option<String> {
        None
    }
    /// Dipanggil sekitar dua kali per detik, juga saat modul tidak tampil.
    fn tick(&mut self, _cfg: &Config) -> Option<Notice> {
        None
    }
    fn click(&mut self, action: u32, cfg: &Config) -> Clicked;
    /// Pilihan gaya: kunci untuk disimpan dan namanya. Yang pertama adalah bawaan.
    fn styles(&self) -> &'static [Style] {
        &[]
    }
    fn style(&self, cfg: &Config) -> &'static str {
        let chosen = cfg.style(self.id());
        self.styles().iter().find(|s| s.0 == chosen).or(self.styles().first()).map_or("", |s| s.0)
    }
    fn set_style(&self, key: &str, cfg: &mut Config) {
        cfg.styles.insert(self.id().into(), key.into());
    }
    /// Roda mouse di atas modul. `false` berarti tidak dipakai.
    fn scroll(&mut self, _steps: i32, _cfg: &Config) -> bool {
        false
    }
    /// Isi menu klik kanan khusus modul ini. Entri segrup harus berurutan.
    fn menu(&self, _cfg: &Config) -> Vec<MenuEntry> {
        Vec::new()
    }
    fn menu_click(&mut self, _id: u32, _cfg: &mut Config) {}
    /// Isi pop-up baru, untuk modul yang membalas klik dengan [`Clicked::OpenPopup`].
    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        None
    }
    /// Perekam clipboard yang sedang berjalan.
    fn clips(&self) -> Option<&Recorder> {
        None
    }
    /// Rak yang menangkap apa saja yang diseret ke modul ini.
    fn shelf(&self) -> Option<&Shelf> {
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
    match module.id() {
        id if is_drawer(id) => drawer::view(modules, cfg, id, detail),
        smart::ID => smart::view(modules, index, cfg, detail),
        _ => module.view(cfg, detail),
    }
}

/// Seperti [`view`], tapi dengan contoh kalau sedang tidak ada yang bisa ditampilkan.
pub fn sample(modules: &[Box<dyn Module>], index: usize, cfg: &Config, detail: Detail) -> Vec<Element> {
    let elements = view(modules, index, cfg, detail);
    if elements.is_empty() { modules[index].example(cfg, detail) } else { elements }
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
        // Lebih baik ringkas daripada tidak kebagian ruang sama sekali.
        Mode::Full if cfg.auto_fit => &[Full, Compact, Mini],
        Mode::Compact if cfg.auto_fit => &[Compact, Mini],
        Mode::Full => &[Full],
        Mode::Compact => &[Compact],
        Mode::Mini => &[Mini],
    };
    details.iter().map(|&detail| view(modules, index, cfg, detail)).filter(|elements| !elements.is_empty()).collect()
}

/// Ikon tiap modul dari font Segoe Fluent Icons.
pub fn glyph(id: &str) -> char {
    match id {
        SYSTEM => '\u{E9D9}',
        "volume" => '\u{E767}',
        "mic" => '\u{E720}',
        "calendar" => '\u{E787}',
        "prayer" => '\u{E708}',
        "stopwatch" => '\u{E823}',
        "actions" => '\u{E945}',
        id if is_drawer(id) => '\u{E8B7}',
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
        "countdown" => '\u{E7C1}',
        "guard" => '\u{EA18}',
        "privacy" => '\u{E7B3}',
        "quake" => '\u{E81D}',
        clipboard::ID => '\u{F0E3}',
        work::ID => '\u{E821}',
        shelf::ID => '\u{E7B8}',
        smart::ID => '\u{EA80}',
        _ => '\u{E80F}',
    }
}

/// Id semua modul, dengan urutan yang sama dengan [`all`].
pub const IDS: [&str; 31] = [
    DRAWER, "drawer2", "drawer3", "weather", "media", "volume", "mic", "todo", "pomodoro", "stopwatch", SYSTEM, "cpu",
    "ram", "gpu", "gpu_temp", "fan", "net", "disk", "battery", "clock", "calendar", "countdown", "prayer", "actions",
    "guard", "privacy", "quake", clipboard::ID, work::ID, shelf::ID, smart::ID,
];

pub fn all(cfg: &Config) -> Vec<Box<dyn Module>> {
    let sampler = stats::Sampler::start(cfg);
    let desk = Desk::default();
    vec![
        Box::new(drawer::Drawer(DRAWER)),
        Box::new(drawer::Drawer("drawer2")),
        Box::new(drawer::Drawer("drawer3")),
        Box::new(weather::Weather::default()),
        Box::new(media::Media::default()),
        Box::new(audio::Volume::default()),
        Box::new(audio::Mic::default()),
        Box::new(todo::Todo::default()),
        Box::new(pomodoro::Pomodoro::new(desk.clone())),
        Box::new(stopwatch::Stopwatch::default()),
        Box::new(system::System::new(sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Cpu, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Ram, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Gpu, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::GpuTemp, sampler.clone())),
        Box::new(fan::Fan::new(sampler.clone())),
        Box::new(net::Net::new(sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Disk, sampler.clone())),
        Box::new(stats::Stat::new(stats::Kind::Battery, sampler.clone())),
        Box::new(clock::Clock::default()),
        Box::new(calendar::Calendar),
        Box::new(countdown::Countdown),
        Box::new(prayer::Prayer::default()),
        Box::new(actions::Actions),
        Box::new(guard::Guard::new(sampler)),
        Box::new(privacy::Privacy::default()),
        Box::new(quake::Quakes::default()),
        Box::new(clipboard::Clipboard::default()),
        Box::new(work::Work::new(desk)),
        Box::new(shelf::ShelfModule::default()),
        Box::new(smart::Smart::default()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn ids_match_the_modules() {
        let modules = all(&Config { modules: Vec::new(), ..Config::default() });
        assert_eq!(modules.iter().map(|m| m.id()).collect::<Vec<_>>(), IDS);
    }

    /// Semua modul dengan data contoh, dalam semua gayanya.
    fn each_style(warm: Duration, mut check: impl FnMut(&str, &str, [Vec<Element>; 3])) {
        let mut cfg = Config { modules: IDS.map(String::from).to_vec(), ..Config::default() };
        cfg.countdown.date = "2027-06-01".into();
        cfg.countdown.title = "Liburan".into();
        cfg.drawer.items = ["media", "todo", "clock"].map(String::from).to_vec();
        cfg.system.items = ["cpu", "ram", "gpu", "gpu_temp"].map(String::from).to_vec();
        cfg.weather.city = "Jakarta".into();
        let mut modules = all(&Config { modules: Vec::new(), ..Config::default() });
        // Statistik baru punya isi setelah dibaca beberapa kali.
        let start = Instant::now();
        while start.elapsed() < warm {
            for module in &mut modules {
                module.tick(&cfg);
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        for (index, module) in modules.iter().enumerate() {
            for (key, _) in module.styles() {
                let mut cfg = cfg.clone();
                module.set_style(key, &mut cfg);
                assert_eq!(module.style(&cfg), *key, "{}", module.id());
                check(module.id(), key, [Detail::Full, Detail::Compact, Detail::Mini].map(|d| sample(&modules, index, &cfg, d)));
            }
        }
    }

    #[test]
    fn every_module_has_styles() {
        for module in all(&Config { modules: Vec::new(), ..Config::default() }) {
            assert!(module.styles().len() >= 4, "{}", module.id());
        }
    }

    #[test]
    fn every_style_gets_narrower_with_less_detail() {
        let theme = crate::render::Theme::new(96, false);
        each_style(Duration::ZERO, |id, style, views| {
            let widths = views.map(|v| theme.widths(&v, 1.0).ideal);
            // Modul lagu kosong selama tidak ada yang diputar, dan laptop tanpa baterai ada juga.
            if widths[0] == 0 {
                return;
            }
            assert!(widths[0] >= widths[1] && widths[1] >= widths[2] && widths[0] > widths[2] && widths[2] <= 50, "{id}/{style}: {widths:?}");
        });
    }

    /// Menggambar semua gaya ke folder sementara: `cargo test module_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn module_sheet() {
        use crate::canvas::Canvas;
        const HEIGHT: usize = 72;
        let backs = [(false, 0x1C1D20u32), (true, 0xEEEFF3)];
        let themes = backs.map(|(light, back)| (crate::render::Theme::new(144, light), back));
        let mut canvas = Canvas::new(8, 8).unwrap();
        let mut sheets: Vec<(String, Vec<Vec<u32>>)> = Vec::new();
        each_style(Duration::from_secs(6), |id, _, views| {
            if sheets.last().is_none_or(|s| s.0 != id) {
                sheets.push((id.into(), Vec::new()));
            }
            let mut rows = vec![Vec::new(); HEIGHT];
            for (theme, back) in &themes {
                let from = rows[0].len();
                for elements in &views {
                    let width = theme.widths(elements, 1.0).ideal;
                    if width == 0 {
                        continue;
                    }
                    theme.paint(&mut canvas, elements, (width, HEIGHT as i32), 1.0, None).unwrap();
                    for (row, line) in rows.iter_mut().zip(canvas.pixels().chunks(width as usize)) {
                        row.extend(line.iter().map(|&p| {
                            let keep = 255 - (p >> 24);
                            [16, 8, 0].iter().fold(0, |sum, s| sum | ((p >> s & 0xFF) + (back >> s & 0xFF) * keep / 255).min(255) << s)
                        }));
                        row.resize(row.len() + 12, *back);
                    }
                }
                for row in &mut rows {
                    row.resize(from + 760, *back);
                }
            }
            sheets.last_mut().unwrap().1.extend(rows);
        });
        for (id, rows) in sheets {
            let (width, height) = (rows[0].len(), rows.len());
            let mut bmp = b"BM".to_vec();
            for value in [54 + width * height * 4, 0, 54, 40, width, height, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
                bmp.extend((value as u32).to_le_bytes());
            }
            for row in rows.iter().rev() {
                bmp.extend(row.iter().flat_map(|p| p.to_le_bytes()));
            }
            std::fs::write(std::env::temp_dir().join(format!("modul-{id}.bmp")), bmp).unwrap();
        }
    }
}
