//! Apa yang sedang dikerjakan pengguna: dipakai bersama Pomodoro, Mode Kerja, dan penjaga fokus.
//!
//! Yang dibaca hanya kapan terakhir ada sentuhan di mouse atau keyboard, bukan apa yang diketik.

use crate::modules::privacy;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

/// Keadaan yang saling dilihat modul-modul kerja.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bench {
    /// Timer Pomodoro sedang berjalan di fase fokus.
    pub focusing: bool,
    /// Detik fokus sejak Sekilas menyala. Bisa mundur kalau ternyata pengguna sedang pergi.
    pub focused: i64,
    /// Sesi fokus yang selesai sejak Sekilas menyala.
    pub rounds: u32,
    /// Lamanya pergi yang belum dijawab pengguna.
    pub away: Option<Duration>,
    /// Mode Kerja sedang merekam.
    pub working: bool,
    /// Gangguan yang diminimalkan penjaga fokus sejak Sekilas menyala.
    pub blocked: u32,
    /// Mode Kerja meminta timernya ikut jalan.
    pub begin: bool,
}

pub type Desk = Arc<Mutex<Bench>>;

/// Lama mouse dan keyboard tidak disentuh.
pub fn idle() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(idle) = pretended() {
        return idle;
    }
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return Duration::ZERO;
    }
    // Keduanya kembali ke nol bersamaan tiap 49 hari, jadi selisihnya tetap benar.
    let quiet = unsafe { GetTickCount() }.wrapping_sub(last.dwTime);
    Duration::from_millis(if quiet > u32::MAX / 2 { 0 } else { quiet.into() })
}

/// Diam buatan untuk uji otomatis, dalam detik, dari file di sebelah exe uji.
#[cfg(debug_assertions)]
fn pretended() -> Option<Duration> {
    let text = std::fs::read_to_string(crate::config::data_file("uji-diam.txt")).ok()?;
    text.trim().parse().ok().map(Duration::from_secs)
}

/// Ada yang sedang menahan layar tetap menyala, seperti pemutar video dan presentasi.
pub fn watching() -> bool {
    const DISPLAY_REQUIRED: u32 = 2;
    let mut state = 0u32;
    let status = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some((&raw mut state).cast()), 4) };
    status.is_ok() && state & DISPLAY_REQUIRED != 0
}

/// Mikrofon sedang dipakai, jadi pengguna mungkin sedang rapat.
pub fn meeting() -> bool {
    privacy::microphone_busy()
}

/// "1 j 40 m", "25 m", atau "40 dtk".
pub fn span(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => format!("{seconds} dtk"),
        (0, minutes) => format!("{minutes} m"),
        (hours, 0) => format!("{hours} j"),
        (hours, minutes) => format!("{hours} j {minutes} m"),
    }
}

/// Seperti [`span`], untuk kalimat: "1 jam 40 menit".
pub fn long_span(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => format!("{seconds} detik"),
        (0, minutes) => format!("{minutes} menit"),
        (hours, 0) => format!("{hours} jam"),
        (hours, minutes) => format!("{hours} jam {minutes} menit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_naturally() {
        assert_eq!([0, 59, 60, 3600, 6000].map(span), ["0 dtk", "59 dtk", "1 m", "1 j", "1 j 40 m"]);
        assert_eq!([5, 720, 7260].map(long_span), ["5 detik", "12 menit", "2 jam 1 menit"]);
        // Hanya dipastikan bisa dibaca; hasilnya tergantung komputernya.
        let _ = (idle(), watching(), meeting());
    }
}
