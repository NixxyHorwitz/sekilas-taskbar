//! Fitur baru per versi, untuk titik penanda di aplikasi pengaturan.
//!
//! Setiap rilis dengan fitur baru menambah barisnya di [`NEWS`].

use crate::config::NewsConfig;
use crate::update::{VERSION, newer};

/// Halaman selain modul.
pub const GENERAL: &str = "umum";
pub const LOOK: &str = "tampilan";

pub struct News {
    pub version: &'static str,
    /// Id modul, atau salah satu halaman di atas.
    pub page: &'static str,
    /// Judul bagian yang diberi titik. Kosong kalau seluruh halamannya baru, atau tidak punya judul.
    pub section: &'static str,
    pub text: &'static str,
}

const fn news(version: &'static str, page: &'static str, section: &'static str, text: &'static str) -> News {
    News { version, page, section, text }
}

pub const NEWS: &[News] = &[
    news("2.5.0", "shelf", "", "Modul baru. Seret file, foto dari web, tautan, atau teks ke sini, lalu lempar ke aplikasi lain."),
    news("2.5.0", "work", "", "Modul baru. Merekam sesi kerja dan merangkumnya, harian maupun mingguan."),
    news("2.5.0", "work", "Penjaga fokus", "Aplikasi pengganggu diminimalkan selama kamu fokus."),
    news("2.5.0", "smart", "", "Modul baru. Isinya berganti sendiri ke yang sedang penting."),
    news("2.5.0", "pomodoro", "Cek aktivitas", "Timer menjeda diri kalau kamu pergi."),
    news("2.5.0", "pomodoro", "Pop-up", "Arahkan mouse ke modulnya untuk melihat tugas dan grafik seminggu."),
    news("2.5.0", "todo", "", "Pilih satu tugas untuk difokuskan, dan Pomodoro mencatat waktunya ke situ."),
    news("2.5.0", GENERAL, "", "Hemat baterai: tanpa charger, animasi berhenti dan pembacaan data melambat."),
];

fn key(news: &News) -> String {
    format!("{} {}", news.page, news.version)
}

/// Yang belum dilihat pengguna.
pub fn unseen(cfg: &NewsConfig) -> Vec<&'static News> {
    NEWS.iter().filter(|n| newer(n.version, &cfg.since) && !cfg.seen.contains(&key(n))).collect()
}

/// Mencatat bahwa satu halaman sudah dibuka, dan mengembalikan yang baru di sana.
pub fn read(cfg: &mut NewsConfig, page: &str) -> Vec<&'static News> {
    let found: Vec<_> = unseen(cfg).into_iter().filter(|n| n.page == page).collect();
    for news in &found {
        let key = key(news);
        if !cfg.seen.contains(&key) {
            cfg.seen.push(key);
        }
    }
    if !found.is_empty() && unseen(cfg).is_empty() {
        read_all(cfg);
    }
    found
}

pub fn read_all(cfg: &mut NewsConfig) {
    (cfg.since, cfg.seen) = (VERSION.into(), Vec::new());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn dots_are_for_updates_and_go_away_once_read() {
        // Pemasangan baru tidak penuh titik.
        assert!(unseen(&Config::default().news).is_empty());
        // Setelan dari versi yang belum mengenal penanda ini.
        let mut cfg = Config::parse("gap = 4").unwrap().news;
        assert_eq!(unseen(&cfg).len(), NEWS.len());
        assert_eq!(read(&mut cfg, "work").len(), 2);
        assert!(read(&mut cfg, "work").is_empty() && read(&mut cfg, "cpu").is_empty());
        assert!(unseen(&cfg).iter().all(|n| n.page != "work") && !unseen(&cfg).is_empty());
        for news in NEWS {
            read(&mut cfg, news.page);
        }
        assert!(unseen(&cfg).is_empty() && cfg.seen.is_empty() && cfg.since == VERSION);
    }

    #[test]
    fn every_entry_points_somewhere() {
        let pages = include_str!("settings/pages.rs");
        for news in NEWS {
            assert!(crate::modules::IDS.contains(&news.page) || [GENERAL, LOOK].contains(&news.page), "{}", news.page);
            assert!(!newer(news.version, VERSION), "{} belum dirilis", news.version);
            assert!(news.section.is_empty() || pages.contains(&format!("section(ui, \"{}\")", news.section)), "{}", news.section);
        }
    }
}
