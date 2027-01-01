//! Membaca waktu dari tulisan biasa, misalnya "besok jam 9 kirim laporan", dan menghitung
//! pengulangannya. Semua waktu dalam menit sejak 1 Januari 1970 menurut jam lokal.

use crate::store::{MONTHS, civil_from_days, days_from_civil, weekday};
use serde::{Deserialize, Serialize};

const DAY: i64 = 1440;
/// Jam pengingat kalau yang ditulis hanya harinya.
const MORNING: i64 = 9 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    /// Senin sampai Jumat.
    Workdays,
    Weekly,
    Monthly,
}

impl Repeat {
    pub fn name(self) -> &'static str {
        match self {
            Self::Never => "",
            Self::Daily => "tiap hari",
            Self::Workdays => "tiap hari kerja",
            Self::Weekly => "tiap minggu",
            Self::Monthly => "tiap bulan",
        }
    }
}

/// Senin adalah 0.
fn day_of_week(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// Kejadian berikutnya sesudah `now`.
pub fn advance(due: i64, repeat: Repeat, now: i64) -> i64 {
    let (first, minute) = (due.div_euclid(DAY), due.rem_euclid(DAY));
    let after = |day: i64| day * DAY + minute > now.max(due);
    let today = now.max(due).div_euclid(DAY);
    match repeat {
        Repeat::Never => None,
        Repeat::Daily => (today..).find(|d| after(*d)),
        Repeat::Workdays => (today..today + 8).find(|d| after(*d) && day_of_week(*d) < 5),
        Repeat::Weekly => (today..today + 15).find(|d| after(*d) && (d - first) % 7 == 0),
        Repeat::Monthly => {
            let (y, m, d) = civil_from_days(first);
            let (ty, tm, _) = civil_from_days(today);
            let months = ty * 12 + tm - 1 - (y * 12 + m - 1);
            (months..months + 3).map(|k| same_day(y, m + k, d)).find(|d| after(*d))
        }
    }
    .map_or(due, |day| day * DAY + minute)
}

/// Tanggal yang sama di bulan lain, atau hari terakhirnya kalau bulannya lebih pendek.
fn same_day(y: i64, month: i64, d: i64) -> i64 {
    let (y, m) = (y + (month - 1).div_euclid(12), (month - 1).rem_euclid(12) + 1);
    let next = if m == 12 { days_from_civil(y + 1, 1, 1) } else { days_from_civil(y, m + 1, 1) };
    days_from_civil(y, m, d).min(next - 1)
}

/// "Besok 09:00", "Senin 09:00", atau "5 Jan 09:00".
pub fn label(due: i64, now: i64) -> String {
    let (day, minute, today) = (due.div_euclid(DAY), due.rem_euclid(DAY), now.div_euclid(DAY));
    let name = match day - today {
        0 => "Hari ini".into(),
        1 => "Besok".into(),
        -1 => "Kemarin".into(),
        2..=6 => weekday(day).to_string(),
        _ => {
            let (y, m, d) = civil_from_days(day);
            let year = if y == civil_from_days(today).0 { String::new() } else { format!(" {y}") };
            format!("{d} {}{year}", &MONTHS[m as usize - 1][..3])
        }
    };
    format!("{name} {:02}:{:02}", minute / 60, minute % 60)
}

/// "TTTT-BB-HH JJ:MM", bentuk yang disimpan di file.
pub fn stamp(due: i64) -> String {
    format!("{} {:02}:{:02}", crate::store::date_text(due.div_euclid(DAY)), due.rem_euclid(DAY) / 60, due.rem_euclid(DAY) % 60)
}

pub fn parse_stamp(text: &str) -> Option<i64> {
    let (date, time) = text.trim().split_once(' ')?;
    let (hour, minute) = time.split_once(':')?;
    let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    ((0..24).contains(&hour) && (0..60).contains(&minute))
        .then_some(())
        .and(crate::store::parse_date(date))
        .map(|day| day * DAY + hour * 60 + minute)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub due: i64,
    pub repeat: Repeat,
    /// Tulisannya tanpa bagian waktu.
    pub rest: String,
}

#[derive(Clone, Default)]
struct Parts {
    day: Option<i64>,
    /// Menit sejak tengah malam, dan apakah pagi atau malamnya sudah jelas.
    time: Option<(i64, bool)>,
    /// Waktu pasti dari "10 menit lagi".
    exact: Option<i64>,
    repeat: Repeat,
}

/// Mencari keterangan waktu di dalam `text`. `None` kalau tidak ada, atau kalau tidak ada lagi
/// yang tersisa untuk dijadikan tugas.
pub fn read(text: &str, now: i64) -> Option<Found> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain: Vec<String> = words.iter().map(|w| w.trim_matches([',', '.', ';', '!', '(', ')']).to_lowercase()).collect();
    let plain: Vec<&str> = plain.iter().map(String::as_str).collect();
    let today = now.div_euclid(DAY);
    let mut parts = Parts::default();
    let mut used = vec![false; words.len()];
    let mut at = 0;
    while at < plain.len() {
        let mut next = parts.clone();
        let taken = take(&plain[at..], today, now, &mut next);
        // Nama hari di tengah kalimat biasanya bukan jadwal: "baca koran Senin lalu".
        let alone = taken == 1 && is_weekday(plain[at]);
        let edge = at == 0 || at + 1 == plain.len() || used[at - 1] || starts_time(&plain[at + 1..]);
        if taken == 0 || alone && !edge {
            at += 1;
            continue;
        }
        parts = next;
        used[at..at + taken].fill(true);
        at += taken;
    }
    let due = settle(&parts, today, now)?;
    let rest: Vec<&str> = words.iter().zip(&used).filter(|(_, used)| !**used).map(|(w, _)| *w).collect();
    let rest = rest.join(" ").trim_matches([',', ' ']).to_string();
    (!rest.is_empty()).then_some(Found { due, repeat: parts.repeat, rest })
}

fn settle(parts: &Parts, today: i64, now: i64) -> Option<i64> {
    if parts.exact.is_some() {
        return parts.exact;
    }
    let repeats = parts.repeat != Repeat::Never;
    if parts.day.is_none() && parts.time.is_none() && !repeats {
        return None;
    }
    let (minute, sure) = parts.time.unwrap_or((MORNING, true));
    // "Jam 3" tanpa pagi atau sore hampir selalu berarti sore.
    let likely = if !sure && minute < 6 * 60 { minute + 720 } else { minute };
    let Some(day) = parts.day else {
        // Yang paling dekat sesudah sekarang.
        let later = (!sure && minute < 720 && !repeats).then_some(minute + 720);
        let options = [Some(likely), later].into_iter().flatten().map(|m| today * DAY + m);
        let due = options.filter(|due| *due > now).min().unwrap_or((today + 1) * DAY + likely);
        let off = parts.repeat == Repeat::Workdays && day_of_week(due.div_euclid(DAY)) >= 5;
        return Some(if off { advance(due, Repeat::Workdays, now) } else { due });
    };
    let due = day * DAY + likely;
    Some(match parts.repeat {
        Repeat::Never if day == today && !sure && due <= now && due + 720 > now && minute < 720 => due + 720,
        Repeat::Never => due,
        repeat if due <= now => advance(due, repeat, now),
        _ => due,
    })
}

const WEEKDAYS: [&str; 7] = ["senin", "selasa", "rabu", "kamis", "jumat", "sabtu", "minggu"];

fn is_weekday(word: &str) -> bool {
    weekday_number(word).is_some()
}

fn weekday_number(word: &str) -> Option<i64> {
    let word = match word {
        "ahad" => "minggu",
        "jum'at" | "jum’at" => "jumat",
        word => word,
    };
    WEEKDAYS.iter().position(|d| *d == word).map(|i| i as i64)
}

fn starts_time(words: &[&str]) -> bool {
    matches!(words.first(), Some(&("jam" | "pukul" | "pkl"))) || words.first().is_some_and(|w| clock(w, false).is_some())
}

/// "9", "9.30", atau "09:30". Tanpa `after_word`, hanya bentuk bertitik dua yang diterima.
fn clock(word: &str, after_word: bool) -> Option<i64> {
    let split = word.split_once(':').or_else(|| word.split_once('.').filter(|_| after_word));
    let (hour, minute) = match split {
        Some((h, m)) if m.len() == 2 => (h, m),
        None if after_word => (word, "0"),
        _ => return None,
    };
    let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
    ((0..=24).contains(&hour) && (0..60).contains(&minute)).then_some(hour % 24 * 60 + minute)
}

fn month(word: &str) -> Option<i64> {
    let short = |name: &str| name[..3].to_lowercase();
    let found = MONTHS.iter().position(|m| m.to_lowercase() == word || short(m) == word);
    found.or(if word == "agt" { Some(7) } else { None }).map(|i| i as i64 + 1)
}

/// Membaca satu keterangan waktu di awal `words`, dan mengembalikan berapa kata yang dipakai.
fn take(words: &[&str], today: i64, now: i64, parts: &mut Parts) -> usize {
    let word = |i: usize| words.get(i).copied().unwrap_or("");
    let number = |i: usize| word(i).parse::<i64>().ok().filter(|n| (1..1000).contains(n));
    let coming = |target: i64| today + (target - day_of_week(today)).rem_euclid(7);
    match word(0) {
        "tiap" | "setiap" => {
            let skip = usize::from(word(1) == "hari" && (is_weekday(word(2)) || word(2) == "kerja"));
            let (repeat, day, taken) = match word(1 + skip) {
                "kerja" => (Repeat::Workdays, None, 3),
                "hari" => (Repeat::Daily, None, 2),
                part @ ("pagi" | "siang" | "sore" | "malam") => {
                    let hour = match part {
                        "pagi" => 7,
                        "siang" => 12,
                        "sore" => 16,
                        _ => 20,
                    };
                    parts.time = parts.time.or(Some((hour * 60, true)));
                    (Repeat::Daily, None, 2)
                }
                "minggu" if skip == 0 => (Repeat::Weekly, None, 2),
                "bulan" => (Repeat::Monthly, None, 2),
                "tanggal" | "tgl" => match number(2).filter(|d| *d <= 31) {
                    Some(d) => {
                        let (y, m, t) = civil_from_days(today);
                        (Repeat::Monthly, Some(same_day(y, if d >= t { m } else { m + 1 }, d)), 3)
                    }
                    None => return 0,
                },
                other => match weekday_number(other) {
                    Some(target) => (Repeat::Weekly, Some(coming(target)), 2 + skip),
                    None => return 0,
                },
            };
            (parts.repeat, parts.day) = (repeat, day.or(parts.day));
            taken
        }
        "hari" if word(1) == "ini" => {
            parts.day = Some(today);
            2
        }
        "hari" if is_weekday(word(1)) => 1 + take(&words[1..], today, now, parts),
        "besok" | "bsk" => {
            parts.day = Some(today + 1);
            1
        }
        "lusa" => {
            parts.day = Some(today + 2);
            1
        }
        "minggu" if word(1) == "depan" => {
            parts.day = Some(today + 7);
            2
        }
        "bulan" if word(1) == "depan" => {
            let (y, m, d) = civil_from_days(today);
            parts.day = Some(same_day(y, m + 1, d));
            2
        }
        "tanggal" | "tgl" => {
            let Some(d) = number(1).filter(|d| *d <= 31) else { return 0 };
            if month(word(2)).is_some() {
                return 1 + take(&words[1..], today, now, parts);
            }
            let (y, m, t) = civil_from_days(today);
            parts.day = Some(same_day(y, if d >= t { m } else { m + 1 }, d));
            2
        }
        "jam" | "pukul" | "pkl" => {
            let half = word(1) == "setengah";
            let Some(time) = clock(word(1 + usize::from(half)), true) else { return 0 };
            // "Jam 2 lagi" bukan jam dua.
            if word(2) == "lagi" {
                return 0;
            }
            let time = if half { (time - 30).rem_euclid(DAY) } else { time };
            let (time, sure, extra) = with_part_of_day(time, word(2 + usize::from(half)));
            parts.time = Some((time, sure));
            2 + usize::from(half) + extra
        }
        "sejam" if word(1) == "lagi" => {
            parts.exact = Some(now + 60);
            2
        }
        "setengah" if (word(1), word(2)) == ("jam", "lagi") => {
            parts.exact = Some(now + 30);
            3
        }
        first => {
            if let (Some(count), "lagi") = (number(0), word(2)) {
                let minutes = match word(1) {
                    "menit" | "mnt" => 1,
                    "jam" => 60,
                    "hari" => {
                        parts.day = Some(today + count);
                        return 3;
                    }
                    "minggu" => {
                        parts.day = Some(today + 7 * count);
                        return 3;
                    }
                    _ => return 0,
                };
                parts.exact = Some(now + count * minutes);
                return 3;
            }
            if let (Some(d), Some(m)) = (number(0).filter(|d| *d <= 31), month(word(1))) {
                let year = word(2).parse::<i64>().ok().filter(|y| (2000..2200).contains(y));
                let this = civil_from_days(today).0;
                let near = same_day(this, m, d);
                parts.day = Some(year.map_or(if near < today { same_day(this + 1, m, d) } else { near }, |y| same_day(y, m, d)));
                return 2 + usize::from(year.is_some());
            }
            if let Some(target) = weekday_number(first) {
                let next = word(1) == "depan";
                let day = coming(target);
                parts.day = Some(if next && day == today { day + 7 } else { day });
                return 1 + usize::from(next);
            }
            if let Some(time) = clock(first, false) {
                let (time, sure, extra) = with_part_of_day(time, word(1));
                parts.time = Some((time, sure || first.len() == 5));
                return 1 + extra;
            }
            0
        }
    }
}

/// Menyesuaikan jam dengan "pagi", "siang", "sore", atau "malam" di belakangnya.
fn with_part_of_day(time: i64, word: &str) -> (i64, bool, usize) {
    let hour = time / 60;
    let time = match word {
        "pagi" | "subuh" => time % 720,
        "siang" if hour < 6 => time + 720,
        "sore" if hour < 12 => time + 720,
        // "Jam 12 malam" adalah akhir hari itu, jadi jatuh di tanggal berikutnya.
        "malam" if (6..=12).contains(&hour) => time + 720,
        "siang" | "sore" | "malam" => time,
        _ => return (time, hour == 0 || hour >= 12, 0),
    };
    (time, true, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::parse_date;

    /// Sabtu, 2 Januari 2027, pukul 10:20.
    fn now() -> i64 {
        parse_stamp("2027-01-02 10:20").unwrap()
    }

    fn check(text: &str, due: &str, repeat: Repeat, rest: &str) {
        let found = read(text, now()).unwrap_or_else(|| panic!("{text}"));
        assert_eq!((stamp(found.due).as_str(), found.repeat, found.rest.as_str()), (due, repeat, rest), "{text}");
    }

    #[test]
    fn everyday_phrases_become_times() {
        use Repeat::*;
        check("besok jam 9 kirim laporan", "2027-01-03 09:00", Never, "kirim laporan");
        check("Kirim laporan besok", "2027-01-03 09:00", Never, "Kirim laporan");
        check("rapat jam 3", "2027-01-02 15:00", Never, "rapat");
        check("jam 9 telepon ibu", "2027-01-02 21:00", Never, "telepon ibu");
        check("jam 9 pagi telepon ibu", "2027-01-03 09:00", Never, "telepon ibu");
        check("makan jam 12", "2027-01-02 12:00", Never, "makan");
        check("15:30 jemput adik", "2027-01-02 15:30", Never, "jemput adik");
        check("bayar kos senin jam 8.30", "2027-01-04 08:30", Never, "bayar kos");
        check("Sabtu jam 7 malam nonton", "2027-01-02 19:00", Never, "nonton");
        check("30 menit lagi angkat jemuran", "2027-01-02 10:50", Never, "angkat jemuran");
        check("setengah jam lagi matikan oven", "2027-01-02 10:50", Never, "matikan oven");
        check("2 jam lagi istirahat", "2027-01-02 12:20", Never, "istirahat");
        check("rapat jam setengah 9 malam", "2027-01-02 20:30", Never, "rapat");
        check("perpanjang STNK 5 feb", "2027-02-05 09:00", Never, "perpanjang STNK");
        check("ulang tahun Budi 1 Januari", "2028-01-01 09:00", Never, "ulang tahun Budi");
        check("bayar listrik tanggal 20 jam 10", "2027-01-20 10:00", Never, "bayar listrik");
        check("servis motor minggu depan", "2027-01-09 09:00", Never, "servis motor");
        check("jam 12 malam tahun baruan", "2027-01-03 00:00", Never, "tahun baruan");
    }

    #[test]
    fn repeats_start_at_the_next_occurrence() {
        use Repeat::*;
        check("tiap hari jam 7 pagi minum obat", "2027-01-03 07:00", Daily, "minum obat");
        check("setiap hari kerja jam 8 absen", "2027-01-04 08:00", Workdays, "absen");
        check("tiap senin jam 10 rapat tim", "2027-01-04 10:00", Weekly, "rapat tim");
        check("tiap hari minggu lari", "2027-01-03 09:00", Weekly, "lari");
        check("tiap malam tulis jurnal", "2027-01-02 20:00", Daily, "tulis jurnal");
        check("bayar kos tiap tanggal 1", "2027-02-01 09:00", Monthly, "bayar kos");
        let next = |due: &str, repeat, now: &str| stamp(advance(parse_stamp(due).unwrap(), repeat, parse_stamp(now).unwrap()));
        assert_eq!(next("2027-01-02 07:00", Daily, "2027-01-05 08:00"), "2027-01-06 07:00");
        assert_eq!(next("2027-01-08 07:00", Workdays, "2027-01-08 07:10"), "2027-01-11 07:00");
        assert_eq!(next("2027-01-04 10:00", Weekly, "2027-01-04 09:00"), "2027-01-11 10:00");
        // Tanggal 31 mundur ke hari terakhir bulan yang lebih pendek.
        assert_eq!(next("2027-01-31 09:00", Monthly, "2027-01-31 09:00"), "2027-02-28 09:00");
        assert_eq!(next("2026-12-31 09:00", Monthly, "2027-04-02 09:00"), "2027-04-30 09:00");
    }

    #[test]
    fn ordinary_sentences_are_left_alone() {
        for text in ["beli susu", "baca koran Senin lalu di kantor", "jam tangan baru", "beli 2 jam dinding", "besok", "harga 15.30", "3 januari", ""] {
            assert_eq!(read(text, now()), None, "{text}");
        }
    }

    #[test]
    fn labels_are_short() {
        let text = |due| label(parse_stamp(due).unwrap(), now());
        assert_eq!(
            ["2027-01-02 15:00", "2027-01-03 09:05", "2027-01-05 09:00", "2027-02-05 09:00", "2028-01-01 00:00", "2027-01-01 08:00"].map(text),
            ["Hari ini 15:00", "Besok 09:05", "Selasa 09:00", "5 Feb 09:00", "1 Jan 2028 00:00", "Kemarin 08:00"]
        );
        assert_eq!(parse_stamp("2027-01-02 25:00"), None);
        assert_eq!(parse_stamp("2027-01-02 00:00"), parse_date("2027-01-02").map(|d| d * 1440));
    }
}
