//! Antrean internet bersama. Semua modul yang butuh data dari internet bergiliran di satu thread,
//! jadi fitur baru tidak menambah thread dan tidak bertanya di saat yang sama.

use crate::platform;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

type Job = Box<dyn FnOnce() + Send>;

/// Jeda mencoba lagi setelah gagal. Gangguan jaringan biasanya cuma sebentar.
const RETRY: [u64; 4] = [5, 15, 30, 60];

/// Menitipkan pekerjaan yang menunggu internet. Langsung kembali.
pub fn ask(job: impl FnOnce() + Send + 'static) {
    static QUEUE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (sender, inbox) = channel::<Job>();
        std::thread::spawn(move || inbox.into_iter().for_each(|job| job()));
        Mutex::new(sender)
    });
    let _ = queue.lock().unwrap().send(Box::new(job));
}

/// Giliran bertanya untuk satu modul: berkala kalau berhasil, lebih cepat kalau gagal.
#[derive(Clone, Default)]
pub struct Pace(Arc<Mutex<Turn>>);

#[derive(Default)]
struct Turn {
    waiting: bool,
    next: Option<Instant>,
    failures: usize,
}

impl Pace {
    /// Menitipkan `work` kalau sudah waktunya. `work` mengembalikan apakah berhasil.
    pub fn run(&self, every: Duration, work: impl FnOnce() -> bool + Send + 'static) {
        if !self.start(Instant::now()) {
            return;
        }
        let turn = self.clone();
        ask(move || {
            let worked = work();
            turn.finish(worked, every, Instant::now());
            platform::wake();
        });
    }

    /// Menganggap jawabannya masih ditunggu, supaya pengujian tidak membuka internet.
    #[cfg(test)]
    pub fn hold(&self) {
        self.0.lock().unwrap().waiting = true;
    }

    fn start(&self, now: Instant) -> bool {
        let mut turn = self.0.lock().unwrap();
        let due = !turn.waiting && turn.next.is_none_or(|next| now >= next);
        turn.waiting |= due;
        due
    }

    fn finish(&self, worked: bool, every: Duration, now: Instant) {
        let mut turn = self.0.lock().unwrap();
        turn.failures = if worked { 0 } else { turn.failures + 1 };
        let pause = if worked { every } else { Duration::from_secs(RETRY[(turn.failures - 1).min(RETRY.len() - 1)]) };
        (turn.waiting, turn.next) = (false, Some(now + pause));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_once_then_waits_its_turn() {
        let (pace, start) = (Pace::default(), Instant::now());
        let at = |s| start + Duration::from_secs(s);
        assert!(pace.start(start) && !pace.start(at(999)));
        pace.finish(true, Duration::from_secs(900), start);
        assert!(!pace.start(at(899)) && pace.start(at(900)));
        // Gagal berkali-kali membuat jedanya makin panjang, sampai satu menit.
        for pause in [5, 15, 30, 60, 60] {
            pace.finish(false, Duration::from_secs(900), start);
            assert!(!pace.start(at(pause - 1)) && pace.start(at(pause)), "{pause}");
        }
    }
}
