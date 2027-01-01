//! Konfigurasi pengguna, disimpan sebagai `config.toml` di sebelah file exe.

use crate::paint;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Sakelar utama. `false` berarti tidak ada yang ditampilkan di taskbar.
    pub enabled: bool,
    /// Jeda pembacaan statistik, dalam milidetik.
    pub refresh_ms: u32,
    /// Modul yang tampil. Urutannya dipakai untuk modul yang belum pernah digeser.
    pub modules: Vec<String>,
    /// "auto" (GPU tersibuk) atau nama GPU persis seperti di menu.
    pub gpu: String,
    pub pomodoro: PomodoroConfig,
    pub media: MediaConfig,
    pub weather: WeatherConfig,
    pub todo: TodoConfig,
    pub fan: FanConfig,
    pub net: NetConfig,
    pub disk: DiskConfig,
    pub clock: ClockConfig,
    pub countdown: CountdownConfig,
    pub prayer: PrayerConfig,
    pub actions: ActionsConfig,
    pub guard: GuardConfig,
    pub privacy: PrivacyConfig,
    pub quake: QuakeConfig,
    pub clipboard: ClipboardConfig,
    pub work: WorkConfig,
    pub shelf: ShelfConfig,
    pub smart: SmartConfig,
    pub saver: SaverConfig,
    #[serde(default = "NewsConfig::before")]
    pub news: NewsConfig,
    /// Jarak antar modul, dalam piksel pada skala 100%.
    pub gap: i32,
    /// Modul dirapatkan, dipindah sisi, dan dilebarkan sendiri sesuai ruang yang ada.
    pub auto_fit: bool,
    pub drawer: DrawerConfig,
    pub drawer2: DrawerConfig,
    pub drawer3: DrawerConfig,
    /// Statistik yang digabung menjadi satu modul.
    pub system: DrawerConfig,
    pub updates: UpdateConfig,
    /// Batas peringatan per modul statistik, dalam persen atau derajat.
    pub alerts: BTreeMap<String, u32>,
    /// Letak modul yang sudah pernah digeser.
    pub positions: BTreeMap<String, Position>,
    /// Gaya tampilan modul lain, dengan kunci dari `Module::styles`.
    pub styles: BTreeMap<String, String>,
    /// Gaya indikator per modul statistik.
    pub looks: BTreeMap<String, Look>,
    /// Warna pilihan pengguna, "#RRGGBB", per modul lalu per kunci dari `paint::roles`.
    pub colors: BTreeMap<String, BTreeMap<String, String>>,
    /// Seberapa rinci dan seberapa besar tiap modul digambar.
    pub displays: BTreeMap<String, Display>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Serinci mungkin selama ruangnya cukup, lalu meringkas sendiri.
    Auto,
    Full,
    Compact,
    Mini,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub mode: Mode,
    /// Ukuran dalam persen.
    pub zoom: u32,
}

/// Batas ukuran modul. Di atas ini isinya tidak muat lagi di tinggi taskbar.
pub const ZOOM: std::ops::RangeInclusive<u32> = 70..=125;

impl Default for Display {
    fn default() -> Self {
        Self { mode: Mode::Auto, zoom: 100 }
    }
}

impl Display {
    pub fn scale(&self) -> f32 {
        self.zoom as f32 / 100.0
    }
}

/// Id modul laci yang pertama. Yang lain baru muncul saat dua modul digabung.
pub const DRAWER: &str = "drawer";
pub const DRAWERS: [&str; 3] = [DRAWER, "drawer2", "drawer3"];
/// Id modul gabungan statistik.
pub const SYSTEM: &str = "system";
/// Modul yang bisa masuk ke gabungan statistik.
pub const STATS: [&str; 8] = ["cpu", "ram", "gpu", "gpu_temp", "disk", "net", "fan", "battery"];

pub fn is_drawer(id: &str) -> bool {
    DRAWERS.contains(&id)
}

pub fn is_stat(id: &str) -> bool {
    STATS.contains(&id)
}

/// Apakah `container` bisa menyimpan modul `id`.
pub fn accepts(container: &str, id: &str) -> bool {
    match container {
        SYSTEM => is_stat(id),
        _ => is_drawer(container) && !is_drawer(id) && id != "smart",
    }
}

/// Isi laci atau gabungan statistik.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrawerConfig {
    /// Modul di dalamnya, berurutan.
    pub items: Vec<String>,
    pub open_on_hover: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrayerConfig {
    /// Nama kota di daftar `modules::prayer::CITIES`, atau kosong untuk mengikuti kota cuaca.
    pub city: String,
    /// Notifikasi saat waktunya tiba.
    pub remind: bool,
    /// Koreksi menit untuk semua waktu.
    pub adjust: i32,
}

impl Default for PrayerConfig {
    fn default() -> Self {
        Self { city: String::new(), remind: true, adjust: 0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActionsConfig {
    /// Id dari `modules::actions::ACTIONS`, berurutan.
    pub items: Vec<String>,
    /// Program, folder, atau alamat web milik pengguna.
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub name: String,
    pub target: String,
}

impl Default for ActionsConfig {
    fn default() -> Self {
        Self { items: ["screenshot", "desktop", "lock"].map(String::from).to_vec(), links: Vec::new() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdateConfig {
    /// Memeriksa versi baru di GitHub dua kali sehari.
    pub check: bool,
    /// Versi yang tidak mau ditawarkan lagi.
    pub skipped: String,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self { check: true, skipped: String::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Di kiri tombol Start; `offset` dihitung dari tepi kiri taskbar.
    Left,
    /// Di kanan tombol aplikasi; `offset` dihitung mundur dari area tray.
    Right,
}

/// Jarak dalam piksel pada skala 100%.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Position {
    pub side: Side,
    pub offset: i32,
    /// Menempel ke modul sebelumnya (atau ke ujung taskbar), jadi ikut bergeser saat modul itu
    /// melebar atau menghilang. `None` di setelan lama; ditebak dari jaraknya.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PomodoroConfig {
    pub style: TimerStyle,
    pub focus_minutes: u32,
    pub short_break_minutes: u32,
    pub long_break_minutes: u32,
    /// Jumlah sesi fokus sebelum istirahat panjang.
    pub rounds: u32,
    /// Fase berikutnya langsung berjalan tanpa diklik.
    pub auto_start: bool,
    /// Warna fase fokus dan istirahat, "#RRGGBB".
    pub focus_color: String,
    pub break_color: String,
    /// Bunyi saat fokus dan istirahat berganti.
    pub sound: bool,
    pub chime: Chime,
    /// 0 sampai 100.
    pub volume: u32,
    /// Timer fokus dijeda kalau mouse dan keyboard diam selama `idle_minutes`.
    pub idle_check: bool,
    pub idle_minutes: u32,
    /// Menonton video dan rapat tetap dihitung walaupun tidak ada yang disentuh.
    pub allow_video: bool,
    pub allow_meeting: bool,
    /// Timer lanjut sendiri begitu pengguna kembali.
    pub resume: bool,
    /// Rinciannya terbuka cukup dengan mengarahkan mouse.
    pub open_on_hover: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimerStyle {
    /// Kapsul yang terisi sesuai sisa waktu.
    Pill,
    /// Piringan yang menyusut seperti timer dapur.
    Dial,
    Tomato,
    /// Deretan balok yang habis satu per satu.
    Blocks,
    /// Kartu angka seperti jam stasiun.
    Flip,
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chime {
    Bell,
    Soft,
    Digital,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    /// Lebar maksimum judul lagu, dalam piksel pada skala 100%.
    pub max_width: i32,
    pub cover: bool,
    pub progress: bool,
    /// Kartu gelap membulat di belakang lagu.
    pub card: bool,
    /// Detail lagu terbuka cukup dengan mengarahkan mouse ke cover.
    pub open_on_hover: bool,
    /// Lirik berjalan. Judul dan penyanyi dikirim ke LRCLIB, jadi mati sampai diminta.
    pub lyrics: bool,
    /// Mencari lirik juga untuk yang diputar di browser.
    pub lyrics_browser: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    /// Nama kota. Selama kosong, tidak ada data yang diminta ke internet.
    pub city: String,
    /// Diisi saat kota dipilih dari hasil pencarian, supaya nama kembar tidak tertukar.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub fahrenheit: bool,
    /// Notifikasi sebelum hujan turun.
    pub rain_alert: bool,
    /// Ikon di taskbar bergerak sesuai cuacanya.
    pub animate: bool,
    /// Langit di pop-up bergerak.
    pub animate_popup: bool,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self { city: String::new(), latitude: None, longitude: None, fahrenheit: false, rain_alert: true, animate: true, animate_popup: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuardConfig {
    pub notify: bool,
    /// Modulnya baru muncul kalau ada masalah.
    pub hide_calm: bool,
    /// Batas dalam persen.
    pub ram: u32,
    pub cpu: u32,
    pub disk: u32,
    /// Batas suhu GPU dalam derajat Celsius.
    pub temperature: u32,
}

impl Default for GuardConfig {
    fn default() -> Self {
        Self { notify: true, hide_calm: false, ram: 90, cpu: 90, disk: 95, temperature: 88 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrivacyConfig {
    /// Tampil juga selama mikrofon dan kamera tidak dipakai.
    pub always: bool,
    pub notify: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuakeConfig {
    /// Notifikasi untuk gempa yang dekat atau dilaporkan terasa di kota pengguna.
    pub notify: bool,
    /// Jarak yang dianggap dekat, dalam kilometer.
    pub radius: u32,
    /// Modulnya hanya tampil kalau gempanya dekat.
    pub near_only: bool,
}

impl Default for QuakeConfig {
    fn default() -> Self {
        Self { notify: true, radius: 300, near_only: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipboardConfig {
    pub record: bool,
    /// Tetap merekam walaupun tombolnya tidak ada di taskbar.
    pub background: bool,
    /// Salinan dihapus setelah sekian hari, kecuali yang disematkan.
    pub days: u32,
    /// Tampilkan isi salinan terakhir di taskbar.
    pub show_last: bool,
    /// Menempel salinan terakhir. Kosong berarti tidak dipakai.
    pub paste_shortcut: String,
    /// Membuka riwayatnya.
    pub open_shortcut: String,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        let (paste_shortcut, open_shortcut) = ("Ctrl+Alt+V".into(), "Ctrl+Alt+C".into());
        Self { record: true, background: false, days: 30, show_last: false, paste_shortcut, open_shortcut }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkConfig {
    /// Mulai merekam sendiri begitu Pomodoro masuk fase fokus.
    pub with_pomodoro: bool,
    /// Pomodoro ikut jalan saat Mode Kerja dimulai.
    pub start_timer: bool,
    /// Sesinya ditutup sendiri setelah pergi sekian menit.
    pub stop_after: u32,
    /// Judul jendela ikut dicatat. Di browser, itu berarti nama halaman yang dibuka.
    pub titles: bool,
    /// Folder proyek yang commit git-nya dihitung.
    pub folders: Vec<String>,
    /// Aplikasi pengganggu diminimalkan selama fokus.
    pub block: bool,
    /// Juga di luar timer fokus, selama Mode Kerja berjalan.
    pub block_always: bool,
    /// Nama proses tanpa ".exe".
    pub block_apps: Vec<String>,
    /// Kata di judul jendela, misalnya "YouTube".
    pub block_words: Vec<String>,
}

impl Default for WorkConfig {
    fn default() -> Self {
        Self {
            with_pomodoro: true,
            start_timer: false,
            stop_after: 45,
            titles: false,
            folders: Vec::new(),
            block: false,
            block_always: false,
            block_apps: Vec::new(),
            block_words: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShelfConfig {
    /// Pop-upnya tetap terbuka saat pindah ke aplikasi lain, supaya isinya bisa dilempar ke sana.
    pub stay_open: bool,
    /// Dihapus dari rak begitu diterima aplikasi lain.
    pub remove_after: bool,
    /// Mengambil gambar dari internet kalau browser hanya memberi alamatnya.
    pub fetch: bool,
    /// WebP dan sejenisnya disimpan sebagai PNG.
    pub to_png: bool,
}

impl Default for ShelfConfig {
    fn default() -> Self {
        Self { stay_open: true, remove_after: false, fetch: true, to_png: true }
    }
}

/// Fitur baru mana yang sudah dilihat pengguna.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NewsConfig {
    /// Semua yang dirilis sampai versi ini dianggap sudah dilihat.
    pub since: String,
    /// Yang lebih baru tapi sudah dibuka, dari `news::read`.
    pub seen: Vec<String>,
}

impl Default for NewsConfig {
    fn default() -> Self {
        Self { since: env!("CARGO_PKG_VERSION").into(), seen: Vec::new() }
    }
}

impl NewsConfig {
    /// Untuk setelan dari versi yang belum mencatatnya.
    fn before() -> Self {
        Self { since: "2.4.0".into(), ..Self::default() }
    }
}

/// Modul yang bisa dijaga Modul Pintar.
pub const WATCHABLE: [&str; 12] =
    ["media", "pomodoro", "todo", "stopwatch", "shelf", "battery", "privacy", "weather", "work", "guard", "prayer", "quake"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartConfig {
    /// Modul yang ikut dijaga walaupun tidak tampil sendiri.
    pub watch: Vec<String>,
    /// Yang sudah punya tempat sendiri di taskbar tidak ditampilkan dua kali.
    pub skip_visible: bool,
    /// Lama pilihan dengan roda mouse bertahan, dalam detik.
    pub hold: u32,
}

impl Default for SmartConfig {
    fn default() -> Self {
        // Yang merekam, memantau terus, atau mengambil data dari internet dipilih sendiri oleh pengguna.
        let watch = WATCHABLE[..7].iter().map(|id| id.to_string()).collect();
        Self { watch, skip_visible: true, hold: 20 }
    }
}

/// Hemat selama laptop memakai baterai.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaverConfig {
    pub on: bool,
    /// Gerakan terus-menerus dihentikan.
    pub still: bool,
    /// Jeda baca statistik selama di baterai, dalam milidetik.
    pub refresh_ms: u32,
}

impl Default for SaverConfig {
    fn default() -> Self {
        Self { on: true, still: true, refresh_ms: 3000 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodoConfig {
    /// Daftar terbuka cukup dengan mengarahkan mouse, tanpa diklik.
    pub open_on_hover: bool,
    /// Tampilkan tugas berikutnya di taskbar, bukan hanya jumlahnya.
    pub show_next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FanSource {
    Fastest,
    Cpu,
    Gpu,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FanConfig {
    pub source: FanSource,
    pub animate: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetConfig {
    /// Tampilkan Mbps, bukan MB/s.
    pub bits: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskConfig {
    /// Huruf drive, misalnya "C".
    pub drive: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClockConfig {
    /// Nama kota di daftar `modules::clock::CITIES`.
    pub city: String,
    pub hour12: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CountdownConfig {
    pub title: String,
    /// "TTTT-BB-HH".
    pub date: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Bar,
    Ring,
    Line,
    Graph,
    Text,
    /// Garis mulus yang bawahnya terisi.
    Area,
    /// Setengah lingkaran seperti speedometer.
    Arc,
    /// Deretan lampu dari hijau ke merah.
    Segments,
    /// Kotak yang terisi dari bawah.
    Fill,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Size {
    Small,
    Normal,
    Large,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub shape: Shape,
    /// "auto" (berubah mengikuti beban) atau kode "#RRGGBB".
    pub color: String,
    /// Hanya dibaca dari setelan versi lama, lalu dipindahkan ke [`Display::zoom`].
    #[serde(skip_serializing)]
    size: Option<Size>,
    pub label: bool,
    /// Latar kartu di belakang indikator.
    pub card: bool,
}

impl Look {
    pub fn new(shape: Shape, color: &str, label: bool, card: bool) -> Self {
        Self { shape, color: color.into(), size: None, label, card }
    }

    /// Warna tetap pilihan pengguna, atau `None` untuk mengikuti beban.
    pub fn rgb(&self) -> Option<u32> {
        parse_color(&self.color)
    }
}

/// "#RRGGBB" ke 0xRRGGBB.
pub fn parse_color(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#').filter(|h| h.len() == 6)?;
    u32::from_str_radix(hex, 16).ok()
}

impl Default for Look {
    fn default() -> Self {
        Self::new(Shape::Bar, "auto", true, false)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            refresh_ms: 1000,
            modules: ["weather", "media", "todo", "pomodoro", "cpu", "ram", "gpu"].map(String::from).to_vec(),
            gpu: "auto".into(),
            pomodoro: PomodoroConfig::default(),
            media: MediaConfig::default(),
            weather: WeatherConfig::default(),
            todo: TodoConfig::default(),
            fan: FanConfig::default(),
            net: NetConfig::default(),
            disk: DiskConfig::default(),
            clock: ClockConfig::default(),
            countdown: CountdownConfig::default(),
            prayer: PrayerConfig::default(),
            actions: ActionsConfig::default(),
            guard: GuardConfig::default(),
            privacy: PrivacyConfig::default(),
            quake: QuakeConfig::default(),
            clipboard: ClipboardConfig::default(),
            work: WorkConfig::default(),
            shelf: ShelfConfig::default(),
            smart: SmartConfig::default(),
            saver: SaverConfig::default(),
            news: NewsConfig::default(),
            gap: 4,
            auto_fit: true,
            drawer: DrawerConfig::default(),
            drawer2: DrawerConfig::default(),
            drawer3: DrawerConfig::default(),
            system: DrawerConfig::default(),
            updates: UpdateConfig::default(),
            alerts: BTreeMap::new(),
            positions: Self::default_positions(),
            styles: BTreeMap::new(),
            looks: BTreeMap::new(),
            colors: BTreeMap::new(),
            displays: BTreeMap::new(),
        }
    }
}

impl Default for PomodoroConfig {
    fn default() -> Self {
        Self {
            style: TimerStyle::Pill,
            focus_minutes: 25,
            short_break_minutes: 5,
            long_break_minutes: 15,
            rounds: 4,
            auto_start: true,
            focus_color: "#FF7A5C".into(),
            break_color: "#4CBF6B".into(),
            sound: true,
            chime: Chime::Bell,
            volume: 70,
            idle_check: true,
            idle_minutes: 5,
            allow_video: true,
            allow_meeting: true,
            resume: true,
            open_on_hover: true,
        }
    }
}

impl Default for TodoConfig {
    fn default() -> Self {
        Self { open_on_hover: false, show_next: true }
    }
}

impl Default for FanConfig {
    fn default() -> Self {
        Self { source: FanSource::Fastest, animate: true }
    }
}

impl Default for DiskConfig {
    fn default() -> Self {
        Self { drive: "C".into() }
    }
}

impl Default for ClockConfig {
    fn default() -> Self {
        Self { city: "Tokyo".into(), hour12: false }
    }
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self { max_width: 150, cover: true, progress: true, card: true, open_on_hover: true, lyrics: false, lyrics_browser: false }
    }
}

impl Config {
    /// Cuaca menempati tempat yang sama dengan cuaca bawaan Windows; sisanya di dekat tray.
    pub fn default_positions() -> BTreeMap<String, Position> {
        BTreeMap::from([("weather".into(), Position { side: Side::Left, offset: 8, attached: None })])
    }

    /// Warna pilihan pengguna. Yang berlaku untuk semua modul kalah dari pilihan modulnya sendiri.
    pub fn color(&self, id: &str, key: &str) -> Option<u32> {
        let find = |id: &str| parse_color(self.colors.get(id)?.get(key)?);
        find(id).or_else(|| find(paint::EVERY))
    }

    pub fn path() -> PathBuf {
        data_file("config.toml")
    }

    pub fn modified() -> Option<SystemTime> {
        modified(&Self::path())
    }

    pub fn load() -> Result<Self, String> {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let cfg = Self::default();
                cfg.save();
                Ok(cfg)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        // Notepad bisa menambahkan BOM di awal file.
        let mut cfg: Self =
            toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.message().to_string())?;
        cfg.refresh_ms = cfg.refresh_ms.clamp(500, 60_000);
        cfg.media.max_width = cfg.media.max_width.clamp(60, 600);
        let p = &mut cfg.pomodoro;
        for minutes in [&mut p.focus_minutes, &mut p.short_break_minutes, &mut p.long_break_minutes] {
            *minutes = (*minutes).clamp(1, 600);
        }
        p.rounds = p.rounds.clamp(1, 8);
        p.volume = p.volume.min(100);
        p.idle_minutes = p.idle_minutes.clamp(1, 60);
        cfg.gap = cfg.gap.clamp(0, 60);
        for position in cfg.positions.values_mut() {
            position.offset = position.offset.clamp(-100, 20_000);
        }
        for (id, look) in &mut cfg.looks {
            let zoom = match look.size.take() {
                Some(Size::Small) => 85,
                Some(Size::Large) => 120,
                _ => continue,
            };
            cfg.displays.entry(id.clone()).or_insert(Display { zoom, ..Display::default() });
        }
        for display in cfg.displays.values_mut() {
            display.zoom = display.zoom.clamp(*ZOOM.start(), *ZOOM.end());
        }
        cfg.clipboard.days = cfg.clipboard.days.clamp(1, 365);
        cfg.work.stop_after = cfg.work.stop_after.clamp(5, 240);
        cfg.smart.hold = cfg.smart.hold.clamp(5, 600);
        cfg.saver.refresh_ms = cfg.saver.refresh_ms.clamp(500, 60_000);
        cfg.quake.radius = cfg.quake.radius.clamp(50, 1000);
        for limit in [&mut cfg.guard.ram, &mut cfg.guard.cpu, &mut cfg.guard.disk, &mut cfg.guard.temperature] {
            *limit = (*limit).clamp(50, 99);
        }
        cfg.prayer.adjust = cfg.prayer.adjust.clamp(-30, 30);
        // Tiap modul hanya boleh berada di satu tempat.
        let mut seen: Vec<String> = Vec::new();
        for container in Self::containers() {
            cfg.group_mut(container).items.retain(|m| accepts(container, m) && !seen.contains(m) && { seen.push(m.clone()); true });
        }
        let mut seen = Vec::new();
        cfg.modules.retain(|m| !seen.contains(m) && { seen.push(m.clone()); true });
        Ok(cfg)
    }

    pub fn save(&self) {
        self.save_to(&Self::path());
    }

    pub fn save_to(&self, path: &Path) {
        // File yang rusak disalin dulu, supaya isinya tidak hilang tertimpa.
        if std::fs::read_to_string(path).is_ok_and(|old| Self::parse(&old).is_err()) {
            let _ = std::fs::copy(path, path.with_extension("toml.bak"));
        }
        if let Ok(body) = toml::to_string_pretty(self) {
            let text = format!(
                "# Perubahan di file ini langsung dipakai begitu disimpan.\n\
                 # Lebih mudah diatur dari aplikasi Sekilas (Win+R, ketik `sekilas`).\n\
                 # Gaya  : [looks.cpu] shape = bar | ring | line | graph | text | area | arc | segments | fill\n\
                 #         color = \"auto\" atau \"#RRGGBB\"\n\
                 #         label = true/false, card = true/false\n\
                 # Ukuran: [displays.cpu] mode = auto | full | compact | mini, zoom = 70 sampai 125\n\n{body}"
            );
            let _ = write_atomic(path, &text);
        }
    }

    /// Menyalakan modul baru untuk setelan dari versi 1, tanpa mengubah yang lain.
    /// `None` kalau `text` bukan dari versi 1.
    pub fn upgraded(text: &str) -> Option<Self> {
        let old = text.lines().take_while(|line| !line.starts_with('[')).all(|line| !line.starts_with("enabled"));
        let mut cfg = Self::parse(text).ok().filter(|_| old)?;
        for id in ["media", "todo", "fan"] {
            if !cfg.shows(id) {
                cfg.modules.push(id.into());
            }
        }
        Some(cfg)
    }

    pub fn shows(&self, id: &str) -> bool {
        self.modules.iter().any(|m| m == id)
    }

    /// Apakah modul ini perlu bekerja: tampil sendiri, atau dijaga Modul Pintar.
    pub fn runs(&self, id: &str) -> bool {
        self.shows(id) || self.shows("smart") && self.smart.watch.iter().any(|m| m == id)
    }

    pub fn toggle(&mut self, id: &str) {
        if self.shows(id) {
            self.modules.retain(|m| m != id);
            return;
        }
        self.show(id);
        // Gabungan yang masih kosong langsung berisi statistik yang sedang dipakai.
        if id == SYSTEM && self.system.items.is_empty() {
            let mut items: Vec<&str> = STATS.into_iter().filter(|id| self.on_bar(id)).collect();
            if items.len() < 2 {
                items = STATS.into_iter().filter(|id| self.on_bar(id) || matches!(*id, "cpu" | "ram" | "gpu")).collect();
            }
            items.into_iter().for_each(|item| self.put(item, Some(SYSTEM)));
        }
    }

    fn show(&mut self, id: &str) {
        if !self.shows(id) {
            self.modules.push(id.into());
        }
    }

    /// Semua modul yang bisa berisi modul lain.
    pub fn containers() -> impl Iterator<Item = &'static str> {
        [SYSTEM].into_iter().chain(DRAWERS)
    }

    pub fn group(&self, container: &str) -> &DrawerConfig {
        match container {
            SYSTEM => &self.system,
            "drawer2" => &self.drawer2,
            "drawer3" => &self.drawer3,
            _ => &self.drawer,
        }
    }

    pub fn group_mut(&mut self, container: &str) -> &mut DrawerConfig {
        match container {
            SYSTEM => &mut self.system,
            "drawer2" => &mut self.drawer2,
            "drawer3" => &mut self.drawer3,
            _ => &mut self.drawer,
        }
    }

    /// Laci atau gabungan yang menyimpan modul ini. Kalau wadahnya dimatikan, isinya kembali
    /// ke taskbar.
    pub fn container(&self, id: &str) -> Option<&'static str> {
        Self::containers().find(|c| self.shows(c) && self.group(c).items.iter().any(|m| m == id))
    }

    /// Apakah modul ini punya tempat sendiri di taskbar.
    pub fn on_bar(&self, id: &str) -> bool {
        self.shows(id) && self.container(id).is_none()
    }

    /// Memindahkan modul ke sebuah wadah, atau kembali ke taskbar. Wadahnya ikut dinyalakan.
    pub fn put(&mut self, id: &str, into: Option<&'static str>) {
        if into.is_some_and(|c| !accepts(c, id)) {
            return;
        }
        for container in Self::containers() {
            self.group_mut(container).items.retain(|m| m != id);
        }
        if let Some(container) = into {
            self.group_mut(container).items.push(id.into());
            self.show(id);
            self.show(container);
        }
    }

    /// Menggabungkan `moved` dengan `target`: masuk ke wadahnya, menjadi gabungan statistik,
    /// atau menjadi laci baru di tempat `target`.
    pub fn merge(&mut self, moved: &str, target: &str) {
        let known = |id: &str| Self::containers().find(|c| *c == id);
        if let (true, true) = (is_drawer(moved), is_drawer(target)) {
            // Isi laci yang diseret pindah semua, lalu lacinya hilang.
            for item in self.group(moved).items.clone() {
                self.put(&item, known(target));
            }
            self.modules.retain(|m| m != moved);
            return;
        }
        for (container, item) in [(target, moved), (moved, target)] {
            if let Some(container) = known(container).filter(|c| accepts(c, item)) {
                let place = self.positions.get(target).copied();
                self.put(item, Some(container));
                if let (true, Some(place)) = (container == moved, place) {
                    self.positions.insert(container.into(), place);
                }
                return;
            }
        }
        let both_stats = is_stat(moved) && is_stat(target);
        let free = DRAWERS.into_iter().find(|d| !self.shows(d) || self.group(d).items.is_empty());
        let container = if both_stats && !self.shows(SYSTEM) { SYSTEM } else { free.unwrap_or(DRAWER) };
        let container = if both_stats && self.on_bar(SYSTEM) { SYSTEM } else { container };
        if !self.shows(container) {
            self.group_mut(container).items.clear();
        }
        if let Some(place) = self.positions.get(target).copied() {
            self.positions.insert(container.into(), place);
        } else {
            self.positions.remove(container);
        }
        self.put(target, Some(container));
        self.put(moved, Some(container));
    }

    /// Mengembalikan semua isi wadah ke taskbar.
    pub fn dissolve(&mut self, container: &str) {
        let place = self.positions.get(container).copied();
        for item in std::mem::take(&mut self.group_mut(container).items) {
            if let Some(place) = place {
                self.positions.insert(item, place);
            }
        }
        self.modules.retain(|m| m != container);
    }

    pub fn style(&self, id: &str) -> &str {
        self.styles.get(id).map_or("", String::as_str)
    }

    pub fn look(&self, id: &str) -> Look {
        self.looks.get(id).cloned().unwrap_or_default()
    }

    pub fn display(&self, id: &str) -> Display {
        self.displays.get(id).copied().unwrap_or_default()
    }

    pub fn set_display(&mut self, id: &str, display: Display) {
        if display == Display::default() {
            self.displays.remove(id);
        } else {
            self.displays.insert(id.into(), display);
        }
    }
}

/// File data di sebelah exe.
pub fn data_file(name: &str) -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name(name)
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Widget dan jendela pengaturan membaca file yang sama, jadi isinya diganti sekaligus.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let draft = path.with_extension("tmp");
    std::fs::write(&draft, text)?;
    std::fs::rename(&draft, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_1_settings_gain_the_new_modules_once() {
        let old = "refresh_ms = 2000\nmodules = [\"pomodoro\", \"cpu\"]\n[pomodoro]\nfocus_minutes = 50\n";
        let cfg = Config::upgraded(old).unwrap();
        assert_eq!(cfg.modules, ["pomodoro", "cpu", "media", "todo", "fan"]);
        assert_eq!((cfg.refresh_ms, cfg.pomodoro.focus_minutes), (2000, 50));
        assert!(Config::upgraded(&toml::to_string_pretty(&cfg).unwrap()).is_none());
    }

    #[test]
    fn partial_file_keeps_defaults_and_clamps() {
        let cfg = Config::parse(
            "\u{feff}refresh_ms = 1\nmodules = [\"cpu\", \"cpu\", \"gpu\"]\n[pomodoro]\nfocus_minutes = 0\n\
             [looks.cpu]\nshape = \"ring\"\ncolor = \"#FF8800\"\n",
        )
        .unwrap();
        assert_eq!(cfg.refresh_ms, 500);
        assert_eq!(cfg.modules, ["cpu", "gpu"]);
        assert_eq!(cfg.pomodoro.focus_minutes, 1);
        assert_eq!(cfg.pomodoro.rounds, 4);
        assert_eq!(cfg.look("cpu").shape, Shape::Ring);
        assert_eq!(cfg.look("cpu").rgb(), Some(0xFF8800));
        assert!(cfg.look("cpu").label);
        assert_eq!(cfg.look("gpu"), Look::default());
    }

    #[test]
    fn round_trips_through_toml() {
        let mut cfg = Config::default();
        cfg.looks.insert("cpu".into(), Look { shape: Shape::Graph, ..Look::default() });
        cfg.positions.insert("cpu".into(), Position { side: Side::Right, offset: 40, attached: Some(true) });
        cfg.set_display("cpu", Display { mode: Mode::Mini, zoom: 110 });
        assert_eq!(Config::parse(&toml::to_string_pretty(&cfg).unwrap()).unwrap(), cfg);
    }

    #[test]
    fn old_indicator_sizes_become_zoom_once() {
        let cfg = Config::parse("[looks.cpu]\nsize = \"large\"\n[looks.ram]\nsize = \"normal\"\n").unwrap();
        assert_eq!((cfg.display("cpu").zoom, cfg.display("ram").zoom), (120, 100));
        let saved = toml::to_string_pretty(&cfg).unwrap();
        assert!(!saved.contains("size ="));
        assert_eq!(Config::parse(&saved).unwrap(), cfg);
    }

    #[test]
    fn switching_the_drawer_off_returns_its_modules() {
        let mut cfg = Config { modules: vec!["cpu".into()], ..Config::default() };
        cfg.put("cpu", Some(DRAWER));
        cfg.put(DRAWER, Some(DRAWER));
        assert_eq!(cfg.drawer.items, ["cpu"]);
        assert!(cfg.on_bar(DRAWER) && !cfg.on_bar("cpu"));
        cfg.toggle(DRAWER);
        assert!(cfg.on_bar("cpu"));
        cfg.put("cpu", None);
        assert!(cfg.drawer.items.is_empty() && cfg.on_bar("cpu"));
    }

    fn merging(ids: &[&str]) -> Config {
        Config { modules: ids.iter().map(|id| id.to_string()).collect(), ..Config::default() }
    }

    #[test]
    fn merging_stats_makes_one_system_module() {
        let mut cfg = merging(&["cpu", "ram", "gpu", "media"]);
        cfg.positions.insert("cpu".into(), Position { side: Side::Left, offset: 70, attached: None });
        cfg.merge("ram", "cpu");
        assert_eq!(cfg.system.items, ["cpu", "ram"]);
        assert_eq!(cfg.positions[SYSTEM].offset, 70);
        assert!(cfg.on_bar(SYSTEM) && !cfg.on_bar("cpu") && cfg.on_bar("gpu"));
        cfg.merge("gpu", SYSTEM);
        assert_eq!(cfg.system.items, ["cpu", "ram", "gpu"]);
        // Gabungan statistik sendiri bisa masuk laci bersama modul lain.
        cfg.merge(SYSTEM, "media");
        assert_eq!(cfg.drawer.items, ["media", SYSTEM]);
        assert_eq!(cfg.modules.iter().filter(|id| cfg.on_bar(id)).collect::<Vec<_>>(), [DRAWER]);
        cfg.dissolve(DRAWER);
        cfg.dissolve(SYSTEM);
        assert!(["cpu", "ram", "gpu", "media"].iter().all(|id| cfg.on_bar(id)) && !cfg.shows(DRAWER));
    }

    #[test]
    fn merging_other_modules_makes_drawers() {
        let mut cfg = merging(&["media", "todo", "clock", "weather", "cpu"]);
        cfg.merge("todo", "media");
        cfg.merge("weather", "clock");
        assert_eq!((cfg.container("todo"), cfg.container("weather")), (Some(DRAWER), Some("drawer2")));
        cfg.merge("cpu", "drawer2");
        cfg.merge("drawer2", DRAWER);
        assert_eq!(cfg.drawer.items, ["media", "todo", "clock", "weather", "cpu"]);
        assert!(!cfg.shows("drawer2"));
        // Laci yang diseret ke atas modul biasa menelan modul itu.
        cfg.put("cpu", None);
        cfg.merge(DRAWER, "cpu");
        assert!(cfg.container("cpu") == Some(DRAWER) && cfg.on_bar(DRAWER));
    }

    #[test]
    fn turning_the_system_module_on_collects_visible_stats() {
        let mut cfg = merging(&["cpu", "disk", "media"]);
        cfg.toggle(SYSTEM);
        assert_eq!(cfg.system.items, ["cpu", "disk"]);
        cfg.toggle(SYSTEM);
        assert!(cfg.on_bar("cpu"));
        let mut cfg = merging(&["media"]);
        cfg.toggle(SYSTEM);
        assert_eq!(cfg.system.items, ["cpu", "ram", "gpu"]);
        assert!(cfg.shows("ram") && !cfg.on_bar("ram"));
    }

    #[test]
    fn a_module_lives_in_one_place_only() {
        let cfg = Config::parse("modules = [\"drawer\", \"system\"]\n[system]\nitems = [\"cpu\", \"media\"]\n[drawer]\nitems = [\"cpu\", \"drawer2\", \"media\"]\n").unwrap();
        assert_eq!((cfg.system.items, cfg.drawer.items), (vec!["cpu".to_string()], vec!["media".to_string()]));
    }

    #[test]
    fn broken_file_is_an_error() {
        assert!(Config::parse("modules = [").is_err());
        assert!(Config::parse("[looks.cpu]\nshape = \"kotak\"").is_err());
    }
}
