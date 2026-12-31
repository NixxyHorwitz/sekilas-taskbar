//! Data milik pengguna di luar setelan: to-do, catatan, dan riwayat Pomodoro.
//!
//! Disimpan sebagai JSON di sebelah exe. Widget dan jendela pengaturan sama-sama
//! membacanya, jadi tiap perubahan langsung ditulis.

use crate::config::{data_file, modified, write_atomic};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notebook {
    /// Yang belum selesai selalu di atas yang sudah.
    pub tasks: Vec<Task>,
    pub notes: Vec<String>,
}

impl Notebook {
    pub fn path() -> PathBuf {
        data_file("todo.json")
    }

    pub fn modified() -> Option<SystemTime> {
        modified(&Self::path())
    }

    /// `Err` berarti filenya ada tapi rusak, jadi tidak boleh ditimpa begitu saja.
    pub fn load() -> Result<Self, String> {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(&self) {
        let path = Self::path();
        if Self::load().is_err() {
            let _ = std::fs::copy(&path, path.with_extension("json.bak"));
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = write_atomic(&path, &text);
        }
    }

    pub fn open_tasks(&self) -> usize {
        self.tasks.iter().filter(|t| !t.done).count()
    }

    pub fn add_task(&mut self, text: &str) {
        let at = self.open_tasks();
        self.tasks.insert(at, Task { text: text.trim().into(), done: false });
    }

    /// Mencentang atau membuka lagi. Tugasnya pindah ke batas antara kedua kelompok.
    /// Mengembalikan tempat barunya.
    pub fn toggle_task(&mut self, index: usize) -> Option<usize> {
        if index >= self.tasks.len() {
            return None;
        }
        let mut task = self.tasks.remove(index);
        task.done = !task.done;
        let at = self.open_tasks();
        self.tasks.insert(at, task);
        Some(at)
    }

    pub fn clear_done(&mut self) {
        self.tasks.retain(|t| !t.done);
    }
}

/// Menit fokus yang selesai per tanggal ("TTTT-BB-HH").
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub focus: BTreeMap<String, u32>,
}

impl History {
    pub fn path() -> PathBuf {
        data_file("riwayat.json")
    }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn add_focus(minutes: u32) {
        let mut history = Self::load();
        *history.focus.entry(date_text(today())).or_default() += minutes;
        if let Ok(text) = serde_json::to_string_pretty(&history) {
            let _ = write_atomic(&Self::path(), &text);
        }
    }

    /// Menit fokus `count` hari terakhir, dari yang terlama. Isinya (hari sejak epoch, menit).
    pub fn recent(&self, count: i64) -> Vec<(i64, u32)> {
        let last = today();
        (last - count + 1..=last)
            .map(|day| (day, self.focus.get(&date_text(day)).copied().unwrap_or(0)))
            .collect()
    }
}

/// Hari ini menurut jam lokal, dalam hari sejak 1 Januari 1970.
pub fn today() -> i64 {
    let now = unsafe { GetLocalTime() };
    days_from_civil(now.wYear.into(), now.wMonth.into(), now.wDay.into())
}

pub fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let day = days_from_civil(y, m, d);
    // Menolak tanggal yang tidak ada, misalnya 31 Februari.
    (parts.next().is_none() && civil_from_days(day) == (y, m, d)).then_some(day)
}

pub fn date_text(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

const WEEKDAYS: [&str; 7] = ["Kamis", "Jumat", "Sabtu", "Minggu", "Senin", "Selasa", "Rabu"];
pub const MONTHS: [&str; 12] = [
    "Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober",
    "November", "Desember",
];

pub fn weekday(day: i64) -> &'static str {
    WEEKDAYS[day.rem_euclid(7) as usize]
}

pub fn long_date(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{}, {d} {} {y}", weekday(day), MONTHS[m as usize - 1])
}

// Algoritme Howard Hinnant untuk kalender Gregorian.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let year_of_era = y - era * 400;
    let day_of_year = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

pub fn civil_from_days(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finished_tasks_sink_below_open_ones() {
        let mut book = Notebook::default();
        for text in ["a", " b ", "c"] {
            book.add_task(text);
        }
        book.toggle_task(0);
        let order = |b: &Notebook| b.tasks.iter().map(|t| (t.text.clone(), t.done)).collect::<Vec<_>>();
        assert_eq!(order(&book), [("b".into(), false), ("c".into(), false), ("a".into(), true)]);
        book.add_task("d");
        assert_eq!(book.tasks[2].text, "d");
        book.toggle_task(3);
        assert_eq!(book.open_tasks(), 4);
        book.toggle_task(0);
        book.clear_done();
        assert_eq!(book.tasks.len(), 3);
        book.toggle_task(99);
    }

    #[test]
    fn dates_round_trip_and_reject_nonsense() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(parse_date("2026-12-31"), Some(20_818));
        assert_eq!(weekday(20_818), "Kamis");
        assert_eq!(long_date(20_818), "Kamis, 31 Desember 2026");
        assert_eq!(date_text(parse_date("2028-02-29").unwrap()), "2028-02-29");
        for bad in ["2027-02-29", "2026-13-01", "besok", "2026-1", ""] {
            assert_eq!(parse_date(bad), None, "{bad}");
        }
    }
}
