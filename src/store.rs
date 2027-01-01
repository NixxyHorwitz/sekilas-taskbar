//! Data milik pengguna di luar setelan: to-do, catatan, dan riwayat Pomodoro.
//!
//! Disimpan sebagai JSON di sebelah exe. Widget dan jendela pengaturan sama-sama
//! membacanya, jadi tiap perubahan langsung ditulis.

use crate::config::{data_file, modified, write_atomic};
use crate::desk::span;
use crate::when::{self, Repeat};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::SystemTime;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub text: String,
    pub done: bool,
    /// Kapan diingatkan, "TTTT-BB-HH JJ:MM" menurut jam lokal.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub due: String,
    #[serde(skip_serializing_if = "never")]
    pub repeat: Repeat,
    /// Pengingat untuk waktu itu sudah muncul.
    #[serde(skip_serializing_if = "not")]
    pub reminded: bool,
    /// Waktu fokus Pomodoro dicatat di tugas ini.
    #[serde(skip_serializing_if = "not")]
    pub active: bool,
    /// Detik fokus yang terkumpul, dan jumlah sesi yang selesai.
    #[serde(skip_serializing_if = "zero")]
    pub focus: u32,
    #[serde(skip_serializing_if = "zero")]
    pub rounds: u32,
}

fn never(repeat: &Repeat) -> bool {
    *repeat == Repeat::Never
}

fn zero(value: &u32) -> bool {
    *value == 0
}

fn not(value: &bool) -> bool {
    !value
}

impl Task {
    /// Waktunya dalam menit sejak 1 Januari 1970, jam lokal.
    pub fn due(&self) -> Option<i64> {
        when::parse_stamp(&self.due)
    }

    pub fn set_due(&mut self, due: Option<(i64, Repeat)>) {
        let (text, repeat) = due.map_or((String::new(), Repeat::Never), |(due, repeat)| (when::stamp(due), repeat));
        if text != self.due || repeat != self.repeat {
            (self.due, self.repeat, self.reminded) = (text, repeat, false);
        }
    }

    /// "Besok 09:00 · tiap hari"
    pub fn due_label(&self, now: i64) -> Option<String> {
        self.due().map(|due| due_label(due, self.repeat, now))
    }

    /// "1 j 40 m · 4 sesi"
    pub fn focus_label(&self) -> Option<String> {
        let time = (self.focus >= 60).then(|| span(self.focus.into()))?;
        Some(if self.rounds > 0 { format!("{time} · {} sesi", self.rounds) } else { time })
    }

    /// Sudah waktunya diingatkan, dan belum pernah.
    fn rings(&self, now: i64) -> bool {
        !self.done && !self.reminded && self.due().is_some_and(|due| due <= now)
    }
}

pub fn due_label(due: i64, repeat: Repeat, now: i64) -> String {
    let text = when::label(due, now);
    if repeat == Repeat::Never { text } else { format!("{text} · {}", repeat.name()) }
}

/// Widget menulis daftar tugas dari dua thread, jadi harus bergiliran.
static TURN: Mutex<()> = Mutex::new(());

/// Tugas yang waktunya kurang dari ini didahulukan di taskbar.
const SOON: i64 = 60;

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
        let _turn = TURN.lock();
        self.write();
    }

    /// Mengubah isi file terbaru dari thread mana pun. File yang rusak dibiarkan.
    #[cfg_attr(test, allow(dead_code))]
    pub fn edit(change: impl FnOnce(&mut Self)) {
        let _turn = TURN.lock();
        let Ok(mut book) = Self::load() else { return };
        let before = book.clone();
        change(&mut book);
        if book != before {
            book.write();
        }
    }

    fn write(&self) {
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
        self.add(Task { text: text.trim().into(), ..Task::default() });
    }

    pub fn add(&mut self, task: Task) {
        let at = self.open_tasks();
        self.tasks.insert(at, task);
    }

    /// Menambah tugas dari tulisan biasa, misalnya "besok jam 9 kirim laporan".
    pub fn add_written(&mut self, text: &str, now: i64) {
        match when::read(text, now) {
            Some(found) => {
                let mut task = Task { text: found.rest, ..Task::default() };
                task.set_due(Some((found.due, found.repeat)));
                self.add(task);
            }
            None => self.add_task(text),
        }
    }

    /// Tugas yang paling perlu dikerjakan: yang waktunya sudah dekat, atau yang paling atas.
    pub fn next(&self, now: i64) -> Option<usize> {
        let open = self.tasks.iter().enumerate().filter(|(_, t)| !t.done);
        let urgent = open.clone().filter_map(|(i, t)| Some((t.due().filter(|due| *due <= now + SOON)?, i))).min();
        urgent.map(|(_, i)| i).or(open.map(|(i, _)| i).next())
    }

    /// Waktu pengingat berikutnya yang belum muncul.
    pub fn next_reminder(&self) -> Option<i64> {
        self.tasks.iter().filter(|t| !t.done && !t.reminded).filter_map(Task::due).min()
    }

    /// Mengambil semua tugas yang waktunya tiba, dan mencatat bahwa sudah diingatkan.
    pub fn ring(&mut self, now: i64) -> Vec<Task> {
        let due = self.tasks.iter_mut().filter(|t| t.rings(now));
        due.map(|task| { task.reminded = true; task.clone() }).collect()
    }

    /// Mencentang atau membuka lagi. Tugasnya pindah ke batas antara kedua kelompok.
    /// Mengembalikan tempat barunya. Tugas berulang tetap di tempatnya dan maju ke waktu berikutnya.
    pub fn toggle_task(&mut self, index: usize, now: i64) -> Option<usize> {
        let task = self.tasks.get_mut(index)?;
        if let (false, true, Some(due)) = (task.done, task.repeat != Repeat::Never, task.due()) {
            let repeat = task.repeat;
            task.set_due(Some((when::advance(due, repeat, now), repeat)));
            return Some(index);
        }
        let mut task = self.tasks.remove(index);
        task.done = !task.done;
        task.active = false;
        let at = self.open_tasks();
        self.tasks.insert(at, task);
        Some(at)
    }

    /// Memilih tugas yang sedang difokuskan, atau melepasnya kalau sudah terpilih.
    pub fn focus_on(&mut self, index: usize) {
        for (i, task) in self.tasks.iter_mut().enumerate() {
            task.active = i == index && !task.active && !task.done;
        }
    }

    #[cfg(test)]
    pub fn focused(&self) -> Option<&Task> {
        self.tasks.iter().find(|t| t.active)
    }

    /// Menambah (atau mengurangi) waktu fokus tugas yang sedang dipilih.
    pub fn credit(&mut self, seconds: i64, rounds: u32) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.active) {
            task.focus = (i64::from(task.focus) + seconds).clamp(0, u32::MAX.into()) as u32;
            task.rounds += rounds;
        }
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

fn minutes(t: SYSTEMTIME) -> i64 {
    days_from_civil(t.wYear.into(), t.wMonth.into(), t.wDay.into()) * 1440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute)
}

/// Sekarang menurut jam lokal, dalam menit sejak 1 Januari 1970.
pub fn now() -> i64 {
    minutes(unsafe { GetLocalTime() })
}

/// Sekarang menurut UTC, dalam menit sejak 1 Januari 1970.
pub fn universal() -> i64 {
    minutes(unsafe { GetSystemTime() })
}

/// "12 mnt lalu", dari lamanya dalam menit.
pub fn ago(minutes: i64) -> String {
    match minutes {
        ..1 => "baru saja".into(),
        1..60 => format!("{minutes} mnt lalu"),
        60..1440 => format!("{} jam lalu", minutes / 60),
        _ => format!("{} hari lalu", minutes / 1440),
    }
}

/// Hari ini menurut jam lokal, dalam hari sejak 1 Januari 1970.
pub fn today() -> i64 {
    now().div_euclid(1440)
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
        book.toggle_task(0, 0);
        let order = |b: &Notebook| b.tasks.iter().map(|t| (t.text.clone(), t.done)).collect::<Vec<_>>();
        assert_eq!(order(&book), [("b".into(), false), ("c".into(), false), ("a".into(), true)]);
        book.add_task("d");
        assert_eq!(book.tasks[2].text, "d");
        book.toggle_task(3, 0);
        assert_eq!(book.open_tasks(), 4);
        book.toggle_task(0, 0);
        book.clear_done();
        assert_eq!(book.tasks.len(), 3);
        assert_eq!(book.toggle_task(99, 0), None);
    }

    #[test]
    fn focus_time_goes_to_the_chosen_task() {
        let mut book = Notebook::default();
        ["a", "b"].iter().for_each(|t| book.add_task(t));
        book.credit(600, 1);
        assert!(book.tasks.iter().all(|t| t.focus == 0));
        book.focus_on(1);
        book.credit(5400, 3);
        book.credit(600, 1);
        assert_eq!(book.focused().and_then(Task::focus_label).as_deref(), Some("1 j 40 m · 4 sesi"));
        book.credit(-9999, 0);
        assert_eq!((book.tasks[1].focus, book.tasks[1].focus_label()), (0, None));
        book.focus_on(0);
        assert_eq!(book.tasks.iter().map(|t| t.active).collect::<Vec<_>>(), [true, false]);
        // Yang selesai tidak lagi dihitung, dan mengklik yang sama melepasnya.
        book.toggle_task(0, 0);
        assert!(book.focused().is_none());
        book.focus_on(0);
        book.focus_on(0);
        assert!(book.focused().is_none());
    }

    #[test]
    fn ages_are_short() {
        assert_eq!([-1, 59, 61, 3000].map(ago), ["baru saja", "59 mnt lalu", "1 jam lalu", "2 hari lalu"]);
    }

    #[test]
    fn reminders_ring_once_and_repeat() {
        let at = |text| when::parse_stamp(text).unwrap();
        let morning = at("2027-01-02 08:00");
        let mut book = Notebook::default();
        for text in ["beli susu", "jam 9 pagi rapat", "tiap hari jam 7 pagi minum obat"] {
            book.add_written(text, morning);
        }
        assert_eq!(book.next_reminder(), Some(at("2027-01-02 09:00")));
        assert!(book.ring(at("2027-01-02 08:59")).is_empty());
        // Sejam sebelumnya sudah didahulukan, walaupun bukan yang teratas.
        assert_eq!((book.next(at("2027-01-02 07:59")), book.next(at("2027-01-02 08:00"))), (Some(0), Some(1)));
        // Laptop baru dinyalakan besoknya: keduanya terlewat dan diingatkan sekaligus.
        let late = at("2027-01-03 10:00");
        assert_eq!(book.ring(late).iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), ["rapat", "minum obat"]);
        assert!(book.ring(late).is_empty() && book.next_reminder().is_none());
        assert_eq!(book.toggle_task(2, late), Some(2));
        assert_eq!((book.tasks[2].done, book.tasks[2].due.as_str()), (false, "2027-01-04 07:00"));
        assert_eq!(book.next_reminder(), Some(at("2027-01-04 07:00")));
        // Tugas tanpa waktu ditulis seperti di versi lama.
        assert_eq!(serde_json::to_string(&book.tasks[0]).unwrap(), r#"{"text":"beli susu","done":false}"#);
        let copy: Notebook = serde_json::from_str(&serde_json::to_string(&book).unwrap()).unwrap();
        assert_eq!(copy, book);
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
