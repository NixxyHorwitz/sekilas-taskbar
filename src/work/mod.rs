//! Mode Kerja: mencatat apa saja yang dikerjakan selama satu sesi, lalu meringkasnya.
//!
//! Yang dicatat hanya lama pemakaian tiap aplikasi, jumlah data internet, dan hasil kerjanya.
//! Ketikan, isi layar, dan kata sandi tidak pernah dibaca. Semuanya tersimpan di komputer ini.

pub mod journal;
pub mod recorder;
pub mod report;

pub use report::{day_report, week_report};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Folder catatannya, di sebelah exe.
pub const FOLDER: &str = "kerja";
/// Label di garis waktu untuk saat pengguna tidak ada.
pub const AWAY: &str = "";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct App {
    pub name: String,
    pub seconds: u32,
    /// Berapa kali dibuka ke depan.
    pub opened: u32,
}

/// Satu sesi kerja, atau gabungan beberapa sesi.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Dalam menit sejak 1 Januari 1970, jam lokal.
    pub start: i64,
    pub end: i64,
    /// Detik bekerja dan detik diam.
    pub active: u32,
    pub away: u32,
    /// Detik terlama bekerja tanpa pergi.
    pub stretch: u32,
    /// Berapa kali pindah aplikasi, dan berapa kali pergi.
    pub switches: u32,
    pub breaks: u32,
    /// Byte yang turun dan naik, untuk seluruh laptop.
    pub down: u64,
    pub up: u64,
    /// Detik fokus dan sesi Pomodoro yang selesai.
    pub focus: u32,
    pub rounds: u32,
    /// Detik mikrofon dipakai.
    pub meeting: u32,
    /// Gangguan yang diminimalkan penjaga fokus.
    pub blocked: u32,
    /// Sesuai urutan pertama kali dibuka.
    pub apps: Vec<App>,
    /// Detik fokus per tugas.
    pub tasks: BTreeMap<String, u32>,
    pub finished: Vec<String>,
    pub downloads: Vec<String>,
    /// Commit git per proyek.
    pub commits: BTreeMap<String, u32>,
    /// Detik per judul jendela, kalau diizinkan.
    pub titles: BTreeMap<String, u32>,
    /// Aplikasi yang paling dipakai tiap menit, sebagai pasangan nama dan jumlah menit berurutan.
    pub line: Vec<(String, u32)>,
}

impl Session {
    pub fn day(&self) -> i64 {
        self.start.div_euclid(1440)
    }

    /// Menjumlahkan sesi lain ke sini. Garis waktunya disambung dengan jeda di antaranya.
    pub fn add(&mut self, other: &Self) {
        if self.start == 0 {
            (self.start, self.end) = (other.start, other.start);
        }
        let gap = (other.start - self.end).max(0) as u32;
        if gap > 0 {
            self.mark(AWAY, gap);
        }
        for (name, minutes) in &other.line {
            self.mark(name, *minutes);
        }
        self.end = self.end.max(other.end);
        self.stretch = self.stretch.max(other.stretch);
        for (mine, theirs) in [
            (&mut self.active, other.active),
            (&mut self.away, other.away),
            (&mut self.switches, other.switches),
            (&mut self.breaks, other.breaks),
            (&mut self.focus, other.focus),
            (&mut self.rounds, other.rounds),
            (&mut self.meeting, other.meeting),
            (&mut self.blocked, other.blocked),
        ] {
            *mine = mine.saturating_add(theirs);
        }
        (self.down, self.up) = (self.down + other.down, self.up + other.up);
        for app in &other.apps {
            let mine = self.app(&app.name);
            (mine.seconds, mine.opened) = (mine.seconds + app.seconds, mine.opened + app.opened);
        }
        for (mine, theirs) in [(&mut self.tasks, &other.tasks), (&mut self.commits, &other.commits), (&mut self.titles, &other.titles)] {
            for (key, value) in theirs {
                *mine.entry(key.clone()).or_default() += value;
            }
        }
        self.finished.extend(other.finished.iter().cloned());
        for file in &other.downloads {
            if !self.downloads.contains(file) {
                self.downloads.push(file.clone());
            }
        }
    }

    pub fn sum<'a>(sessions: impl IntoIterator<Item = &'a Self>) -> Self {
        let mut all = Self::default();
        sessions.into_iter().for_each(|s| all.add(s));
        all
    }

    fn app(&mut self, name: &str) -> &mut App {
        let at = self.apps.iter().position(|a| a.name == name).unwrap_or_else(|| {
            self.apps.push(App { name: name.into(), ..App::default() });
            self.apps.len() - 1
        });
        &mut self.apps[at]
    }

    fn mark(&mut self, name: &str, minutes: u32) {
        match self.line.last_mut() {
            Some((last, length)) if last == name => *length += minutes,
            _ => self.line.push((name.into(), minutes)),
        }
    }

    /// Aplikasi yang paling lama dipakai, dari yang terlama.
    pub fn top_apps(&self, count: usize) -> Vec<&App> {
        let mut apps: Vec<&App> = self.apps.iter().filter(|a| a.seconds >= 30).collect();
        apps.sort_by_key(|a| std::cmp::Reverse(a.seconds));
        apps.truncate(count);
        apps
    }

    /// Tugas dengan waktu fokusnya, dan apakah selesai di sesi ini.
    pub fn top_tasks(&self, count: usize) -> Vec<(&str, u32, bool)> {
        let mut tasks: Vec<_> = self.tasks.iter().map(|(name, seconds)| (name.as_str(), *seconds, self.finished.contains(name))).collect();
        tasks.extend(self.finished.iter().filter(|name| !self.tasks.contains_key(*name)).map(|name| (name.as_str(), 0, true)));
        tasks.sort_by_key(|t| std::cmp::Reverse(t.1));
        tasks.truncate(count);
        tasks
    }

    #[cfg(test)]
    pub fn example(start: i64) -> Self {
        let app = |name: &str, seconds, opened| App { name: name.into(), seconds, opened };
        let line = [("VS Code", 38), ("Chrome", 12), ("VS Code", 25), (AWAY, 14), ("Discord", 6), ("Chrome", 20), ("VS Code", 47), ("Word", 18)];
        Self {
            start, end: start + 180, active: 9960, away: 840, stretch: 4500, switches: 64, breaks: 1, down: 1_340_000_000, up: 212_000_000,
            focus: 6000, rounds: 4, meeting: 0, blocked: 2,
            apps: vec![app("VS Code", 6600, 22), app("Chrome", 1920, 25), app("Discord", 360, 6), app("Word", 1080, 3), app("File Explorer", 90, 8)],
            tasks: [("Desain ulang halaman depan".to_string(), 4200), ("Kirim laporan keuangan ke pak Budi".to_string(), 1800)].into(),
            finished: vec!["Kirim laporan keuangan ke pak Budi".into()],
            downloads: vec!["brief.pdf".into()],
            commits: [("sekilas".to_string(), 3)].into(),
            titles: BTreeMap::new(),
            line: line.map(|(n, m)| (n.to_string(), m)).to_vec(),
        }
    }
}

/// Hari Senin di minggu yang sama.
pub fn monday(day: i64) -> i64 {
    // 1 Januari 1970 adalah hari Kamis.
    day - (day + 3).rem_euclid(7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{parse_date, weekday};

    #[test]
    fn sessions_add_up_to_a_day() {
        let morning = Session::example(20_820 * 1440 + 540);
        let evening = Session { start: morning.end + 60, end: morning.end + 240, ..morning.clone() };
        let day = Session::sum([&morning, &evening]);
        assert_eq!((day.start, day.end, day.active, day.stretch), (morning.start, evening.end, 2 * morning.active, morning.stretch));
        assert_eq!((day.apps.len(), day.apps[0].opened, day.commits["sekilas"], day.downloads.len()), (5, 44, 6, 1));
        // Istirahat di antara dua sesi ikut terlihat.
        let minutes: u32 = day.line.iter().map(|l| l.1).sum();
        assert_eq!(i64::from(minutes), day.end - day.start);
        assert_eq!(day.line[8], (AWAY.to_string(), 60));
        assert_eq!(day.top_apps(2).iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["VS Code", "Chrome"]);
        assert_eq!(morning.top_tasks(5)[1], ("Kirim laporan keuangan ke pak Budi", 1800, true));
    }

    #[test]
    fn weeks_start_on_monday() {
        for date in ["2026-12-28", "2027-01-02", "2027-01-03"] {
            let first = monday(parse_date(date).unwrap());
            assert_eq!((weekday(first), first), ("Senin", parse_date("2026-12-28").unwrap()));
        }
    }
}
