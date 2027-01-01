//! Ringkasan dalam bentuk teks, untuk ditempel di chat, dokumen, atau laporan.

use super::Session;
use crate::desk::long_span;
use crate::modules::details::size;
use crate::store::{MONTHS, civil_from_days, long_date, weekday};
use std::fmt::Write;

/// "09.15"
pub fn clock(minute: i64) -> String {
    let minute = minute.rem_euclid(1440);
    format!("{:02}.{:02}", minute / 60, minute % 60)
}

/// "28 Desember"
pub fn short_date(day: i64) -> String {
    let (_, m, d) = civil_from_days(day);
    format!("{d} {}", MONTHS[m as usize - 1])
}

fn time(seconds: u32) -> String {
    long_span(seconds.into())
}

fn body(text: &mut String, all: &Session) {
    if all.focus >= 60 {
        let _ = write!(text, "Fokus: {} ({} sesi Pomodoro)", time(all.focus), all.rounds);
        text.push('\n');
    }
    if all.stretch >= 60 {
        let _ = writeln!(text, "Paling lama tanpa jeda: {}", time(all.stretch));
    }
    let _ = writeln!(text, "Internet: turun {}, naik {}", size(all.down), size(all.up));
    let _ = writeln!(text, "Pindah aplikasi: {} kali", all.switches);
    if all.meeting >= 60 {
        let _ = writeln!(text, "Mikrofon dipakai: {}", time(all.meeting));
    }
    if all.blocked > 0 {
        let _ = writeln!(text, "Gangguan yang ditahan: {}", all.blocked);
    }
    let mut list = |title: &str, lines: Vec<String>| {
        if !lines.is_empty() {
            let _ = writeln!(text, "\n{title}");
            for line in lines {
                let _ = writeln!(text, "- {line}");
            }
        }
    };
    list("Aplikasi", all.top_apps(8).iter().map(|a| format!("{}: {}, dibuka {} kali", a.name, time(a.seconds), a.opened)).collect());
    let task = |(name, seconds, done): &(&str, u32, bool)| {
        let spent = if *seconds >= 60 { format!(": {}", time(*seconds)) } else { String::new() };
        format!("{name}{spent}{}", if *done { " (selesai)" } else { "" })
    };
    list("Tugas", all.top_tasks(20).iter().map(task).collect());
    list("Commit", all.commits.iter().map(|(name, count)| format!("{name}: {count}")).collect());
    list("File yang diunduh", all.downloads.iter().take(20).cloned().collect());
    let mut titles: Vec<_> = all.titles.iter().filter(|t| *t.1 >= 60).collect();
    titles.sort_by_key(|t| std::cmp::Reverse(t.1));
    list("Jendela", titles.iter().take(10).map(|(title, seconds)| format!("{title}: {}", time(**seconds))).collect());
}

pub fn day_report(day: i64, sessions: &[Session]) -> String {
    let all = Session::sum(sessions);
    let mut text = format!("Ringkasan kerja {}\n", long_date(day));
    if sessions.is_empty() {
        return text + "Belum ada yang dicatat.\n";
    }
    let _ = writeln!(text, "{} sampai {}, {} sesi", clock(all.start), clock(all.end), sessions.len());
    let _ = writeln!(text, "Bekerja: {}, diam: {}", time(all.active), time(all.away));
    body(&mut text, &all);
    text
}

/// `days` berisi tujuh hari mulai `first`.
pub fn week_report(first: i64, days: &[Vec<Session>]) -> String {
    let all = Session::sum(days.iter().flatten());
    let mut text = format!("Laporan kerja {} sampai {}\n", short_date(first), short_date(first + 6));
    if all.active == 0 {
        return text + "Belum ada yang dicatat.\n";
    }
    let worked = days.iter().filter(|d| !d.is_empty()).count() as u32;
    let _ = writeln!(text, "Bekerja: {} dalam {worked} hari, rata-rata {} per hari", time(all.active), time(all.active / worked.max(1)));
    for (sessions, day) in days.iter().zip(first..) {
        let day_sum: u32 = sessions.iter().map(|s| s.active).sum();
        if day_sum > 0 {
            let _ = writeln!(text, "- {}: {}", weekday(day), time(day_sum));
        }
    }
    body(&mut text, &all);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::parse_date;

    #[test]
    fn reports_read_like_a_summary() {
        let day = parse_date("2027-01-02").unwrap();
        let session = Session::example(day * 1440 + 555);
        let text = day_report(day, std::slice::from_ref(&session));
        for line in [
            "Ringkasan kerja Sabtu, 2 Januari 2027",
            "09.15 sampai 12.15, 1 sesi",
            "Bekerja: 2 jam 46 menit, diam: 14 menit",
            "Fokus: 1 jam 40 menit (4 sesi Pomodoro)",
            "- VS Code: 1 jam 50 menit, dibuka 22 kali",
            "- Kirim laporan keuangan ke pak Budi: 30 menit (selesai)",
            "- sekilas: 3",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        let week = week_report(day - 5, &[vec![], vec![session.clone()], vec![], vec![], vec![], vec![session], vec![]]);
        assert!(week.contains("Laporan kerja 28 Desember sampai 3 Januari"), "{week}");
        assert!(week.contains("5 jam 32 menit dalam 2 hari, rata-rata 2 jam 46 menit") && week.contains("- Selasa: 2 jam 46 menit"), "{week}");
        assert!(day_report(day, &[]).contains("Belum ada"));
    }
}
