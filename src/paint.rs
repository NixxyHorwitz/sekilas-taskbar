//! Warna pilihan pengguna untuk tiap modul.
//!
//! Modul dan pop-up tetap menggambar dengan warna bawaannya. Kanvas lalu menukarnya dengan
//! pilihan pengguna, jadi satu warna otomatis berganti di semua tempat ia dipakai.

use crate::canvas::Canvas;
use crate::config::{Config, is_stat};
use crate::modules::actions;
use crate::popup::work;
use crate::render::Theme;
use crate::sky;

/// Kunci di `colors` yang berlaku untuk semua modul, kecuali yang punya pilihan sendiri.
pub const EVERY: &str = "semua";
pub const ACCENT: &str = "aksen";
pub const TEXT: &str = "teks";
pub const BACK: &str = "latar";

/// Satu warna yang bisa diganti.
pub struct Role {
    pub key: &'static str,
    pub name: &'static str,
    pub detail: &'static str,
    /// Warna bawaan yang ditukar, dan seberapa jauh penggantinya dicerahkan atau digelapkan
    /// dalam persen. Kosong untuk tulisan dan latar, yang bawaannya mengikuti tema.
    shades: Vec<(u32, i32)>,
}

impl Role {
    /// Warna bawaannya, untuk ditampilkan di pengaturan.
    pub fn usual(&self) -> Option<u32> {
        self.shades.iter().find(|s| s.1 == 0).map(|s| s.0)
    }
}

/// Biru Sekilas: di taskbar, di pop-up, dan di ikon, masing-masing untuk tema gelap dan terang.
const BLUES: [u32; 6] = [0x4CC2FF, 0x0067C0, 0x6BA5FF, 0x1A63E6, 0x1A6DFF, 0x2F80FF];

fn role(key: &'static str, name: &'static str, shades: &[(u32, i32)]) -> Role {
    Role { key, name, detail: "", shades: shades.to_vec() }
}

/// Warna utama, ditambah warna khas modulnya.
fn accent(own: &[u32]) -> Role {
    let shades = own.iter().chain(&BLUES).map(|&c| (c, 0)).collect();
    Role { key: ACCENT, name: "Warna utama", detail: "Ikon, garis, cincin, dan tombol", shades }
}

/// Semua warna modul `id` yang bisa diganti, selain yang sudah ada di halamannya sendiri.
pub fn roles(id: &str) -> Vec<Role> {
    let heat = || {
        [
            role("tinggi", "Beban tinggi", &[(0xFCA03D, 0)]),
            role("gawat", "Beban gawat", &[(0xFF5F57, 0)]),
            role("lampu", "Lampu aman", &[(0x52C77A, 0)]),
        ]
    };
    let card = || role("kartu", "Kartu angka", &[(0x34363F, 0), (0x2B2E37, 0), (0x3A3C44, 12), (0x26272D, 0), (0xFDFDFE, 12), (0xE9EBF0, 0)]);
    let mut list = Vec::new();
    match id {
        "calendar" => {
            list.push(accent(&[]));
            list.push(role("lembar", "Kepala kalender", &[(0xE5484D, 0)]));
            list.push(role("libur", "Hari Minggu", &[(0xFF7A78, 0), (0xC62F33, 0)]));
        }
        "countdown" => list.extend([accent(&[0x7C5CFC]), card()]),
        "clock" | "stopwatch" => list.extend([accent(&[]), card()]),
        "pomodoro" => list.extend([card(), role("daun", "Daun tomat", &[(0x3E9B52, 0), (0x6FCF7C, 30)])]),
        "prayer" => list.push(accent(&[0x1F9D72])),
        "guard" => {
            list.push(accent(&[]));
            list.push(role("aman", "Aman", &[(0x1F9D72, 0)]));
            list.push(role("masalah", "Ada masalah", &[(0xD97A1E, 0)]));
        }
        "privacy" => {
            list.push(accent(&[]));
            list.push(role("dipakai", "Sedang dipakai", &[(0x1F9D55, 0)]));
            list.push(role("tenang", "Tidak dipakai", &[(0x5B6472, 0)]));
        }
        "quake" => {
            list.push(accent(&[]));
            list.push(role("kecil", "Di bawah M 4", &[(0x3C8D5A, 0)]));
            list.push(role("sedang", "M 4 sampai 5", &[(0xC98A1B, 0)]));
            list.push(role("kuat", "M 5 sampai 6", &[(0xD9622B, 0)]));
            list.push(role("besar", "M 6 ke atas", &[(0xC8372D, 0)]));
        }
        "work" => {
            list.push(accent(&[]));
            list.push(role("kerja", "Sedang bekerja", &[(0x1F9D72, 0)]));
            list.push(role("santai", "Tidak merekam", &[(0x5B6472, 0)]));
            let apps = ["Aplikasi ke-1", "Aplikasi ke-2", "Aplikasi ke-3", "Aplikasi ke-4", "Aplikasi ke-5"];
            let keys = ["app1", "app2", "app3", "app4", "app5"];
            list.extend(keys.iter().zip(apps).zip(work::COLORS).map(|((key, name), color)| role(key, name, &[(color & 0xFF_FFFF, 0)])));
        }
        "shelf" => {
            list.push(accent(&[]));
            list.push(role("rak", "Rak", &[(0xE07B1A, 0)]));
        }
        "mic" => {
            list.push(accent(&[]));
            list.push(role("nyala", "Nyala", &[(0x3FB96A, 0)]));
            list.push(role("mati", "Dimatikan", &[(0xFF5F57, 0)]));
        }
        "net" => {
            list.push(accent(&[]));
            list.push(role("unduh", "Unduh", &[(0x2ED3B7, 0)]));
            list.push(role("unggah", "Unggah", &[(0xFFA24D, 0)]));
        }
        "system" => {
            list.push(accent(&[]));
            let parts = [
                ("cpu", "CPU", 0x4CB4FF),
                ("ram", "RAM", 0xB08CFF),
                ("gpu", "GPU", 0x5FCB73),
                ("gpu_temp", "Suhu GPU", 0xFF8C52),
                ("disk", "Disk", 0xFFC43D),
                ("net", "Internet: unduh", 0x2ED3B7),
                ("unggah", "Internet: unggah", 0xFFA24D),
                ("fan", "Kipas", 0x9DB2CE),
                ("battery", "Baterai", 0x8FD14F),
            ];
            list.extend(parts.map(|(key, name, color)| role(key, name, &[(color, 0)])));
            list.extend(heat());
        }
        "todo" => {
            list.push(accent(&[]));
            list.push(role("kertas", "Kertas tempel", &[(0xFFC94D, 0), (0xFFE08A, 30)]));
            list.push(role("terlambat", "Terlambat", &[(0xFF8A7A, 0), (0xC42B1C, 0)]));
        }
        "actions" => {
            list.push(accent(&[]));
            list.extend(actions::colors().map(|(key, name, color)| role(key, name, &[(color, 0)])));
        }
        "media" => {
            list.push(accent(&[]));
            list.push(role("pesan", "Pesan gangguan", &[(0xFFC27A, 0), (0x9A5300, 0), (0xFFA23C, 0)]));
        }
        "weather" => {
            list.push(accent(&[]));
            let sky = sky::BACKS.iter().flat_map(|b| [(b.0 & 0xFF_FFFF, 0), (b.1 & 0xFF_FFFF, 22)]).collect();
            list.push(Role { key: "langit", name: "Langit di pop-up", detail: "Otomatis: mengikuti cuaca, siang dan malam", shades: sky });
            list.push(role("matahari", "Matahari", &[(0xFF9F1C, 0), (0xFFE27A, 45), (0xFFE9A8, 45)]));
            list.push(role("bulan", "Bulan dan bintang", &[(0xF2C65A, 0), (0xFFF3C4, 45)]));
            list.push(role("awan", "Awan", &[(0xFEFEFF, 0), (0xC3D4F2, -18), (0xDCE4F2, -6), (0x93A4C3, -38), (0x9FAECB, -38), (0x5D6C8E, -58)]));
            list.push(role("hujan", "Hujan", &[(0x2F8BFF, 0), (0x8AD0FF, 40), (0xBFE2FF, 55), (0x7CC8FF, 0), (0x0A6AC2, 0)]));
            list.push(role("petir", "Petir", &[(0xFFA51F, 0), (0xFFEB70, 45), (0xFFF3B0, 60)]));
            list.push(role("salju", "Salju", &[(0xFDFEFF, 0), (0xD5E8FF, -10)]));
            list.push(role("suhu", "Batang suhu", &[(0xFFB454, 0)]));
        }
        id if is_stat(id) => {
            list.push(Role { name: "Beban normal", detail: "Dipakai selama warna indikatornya otomatis", ..accent(&[]) });
            list.extend(heat());
        }
        _ => list.push(accent(&[])),
    }
    list.extend(common());
    list
}

/// Tulisan dan latar, yang dimiliki semua modul.
fn common() -> [Role; 2] {
    [
        Role { key: TEXT, name: "Tulisan", detail: "Otomatis: putih atau hitam, mengikuti taskbar", shades: Vec::new() },
        Role { key: BACK, name: "Latar", detail: "Otomatis: tembus pandang, atau kartu bawaan gayanya", shades: Vec::new() },
    ]
}

/// Yang bisa diganti sekaligus untuk semua modul.
pub fn shared() -> Vec<Role> {
    std::iter::once(accent(&[])).chain(common()).collect()
}

/// Mencampur dengan putih (`percent` di atas nol) atau hitam.
fn shade(color: u32, percent: i32) -> u32 {
    let (target, part) = (if percent > 0 { 255.0 } else { 0.0 }, percent.abs() as f32 / 100.0);
    let channel = |shift: u32| {
        let value = (color >> shift & 0xFF) as f32;
        ((value + (target - value) * part).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Apakah tulisan hitam lebih terbaca daripada putih di atas warna ini.
pub fn is_bright(color: u32) -> bool {
    let channel = |shift: u32| (color >> shift & 0xFF) as f32;
    channel(16) * 0.299 + channel(8) * 0.587 + channel(0) * 0.114 > 165.0
}

/// Pilihan warna satu modul, siap dipakai menggambar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coat {
    /// Warna bawaan dan penggantinya, 0xRRGGBB.
    dyes: Vec<(u32, u32)>,
    pub text: Option<u32>,
    pub back: Option<u32>,
}

impl Coat {
    pub fn of(cfg: &Config, id: &str) -> Self {
        // Hampir semua modul memakai warna bawaan, jadi daftarnya tidak perlu disusun.
        if !cfg.colors.contains_key(id) && !cfg.colors.contains_key(EVERY) {
            return Self::default();
        }
        let back = cfg.color(id, BACK);
        let contrast = back.map(|back| if is_bright(back) { 0x1A1A1A } else { 0xFFFFFF });
        let chosen = roles(id).into_iter().filter_map(|role| Some((cfg.color(id, role.key)?, role.shades)));
        let dyes = chosen.flat_map(|(color, shades)| shades.into_iter().map(move |(from, by)| (from, shade(color, by)))).collect();
        Self { dyes, text: cfg.color(id, TEXT).or(contrast), back }
    }

    /// Dipakai sampai mantel lain dipakai.
    pub fn wear(&self, theme: &Theme, canvas: &mut Canvas) {
        theme.coat.set((self.text, self.back));
        canvas.dyes.clone_from(&self.dyes);
    }

    /// Hanya warnanya: tulisan dan latar pop-up harus tetap terbaca.
    pub fn for_popup(self) -> Self {
        Self { text: None, back: None, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::IDS;

    #[test]
    fn every_default_belongs_to_one_role() {
        for id in IDS {
            let (mut seen, mut keys) = (Vec::new(), Vec::new());
            for role in roles(id) {
                assert!(!keys.contains(&role.key), "{id}: {}", role.key);
                keys.push(role.key);
                for (color, _) in role.shades {
                    assert!(!seen.contains(&color), "{id}: {color:06X}");
                    seen.push(color);
                }
            }
            assert!(keys.contains(&TEXT) && keys.contains(&BACK));
        }
    }

    #[test]
    fn own_colours_win_over_shared_ones() {
        let cfg = Config::parse("[colors.semua]\naksen = \"#112233\"\nteks = \"#FF0000\"\n[colors.weather]\naksen = \"#FFEE00\"\nhujan = \"salah\"\nlatar = \"#FFFFFF\"").unwrap();
        let (weather, quake) = (Coat::of(&cfg, "weather"), Coat::of(&cfg, "quake"));
        assert!(weather.dyes.contains(&(0x4CC2FF, 0xFFEE00)) && quake.dyes.contains(&(0x4CC2FF, 0x112233)));
        assert!(!weather.dyes.iter().any(|d| d.0 == 0x2F8BFF));
        assert_eq!((weather.text, weather.back, quake.text, quake.back), (Some(0xFF0000), Some(0xFFFFFF), Some(0xFF0000), None));
        assert_eq!(Coat::of(&Config::default(), "weather"), Coat::default());
        // Tanpa pilihan, tulisannya menyesuaikan latar.
        let cfg = Config::parse("[colors.quake]\nlatar = \"#FFE0A0\"").unwrap();
        assert_eq!(Coat::of(&cfg, "quake").text, Some(0x1A1A1A));
        assert_eq!((shade(0x808080, 100), shade(0x808080, -50), shade(0x123456, 0)), (0xFFFFFF, 0x404040, 0x123456));
    }
}
