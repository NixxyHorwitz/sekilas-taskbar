//! Perekam clipboard. Satu thread yang tidur sampai Windows memberi tahu ada salinan baru.

pub mod shortcut;
mod store;
pub mod system;

pub use store::{Clip, Kind};

use crate::cover::Picture;
use crate::platform;
use crate::store::now;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::Store;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

/// Aplikasi sering mengisi clipboard dalam beberapa langkah.
const SETTLE: Duration = Duration::from_millis(70);
/// Berapa kali mencoba membuka clipboard yang sedang dipegang, masing-masing setengah detik.
const PATIENCE: u32 = 10;
/// Yang kedaluwarsa juga dibuang selama tidak ada yang disalin.
const TIDY: Duration = Duration::from_secs(3600);
/// Gambar kecil yang disimpan di memori selama pop-upnya terbuka.
const PICTURES: usize = 80;

pub enum Job {
    /// Clipboard berubah.
    Changed,
    /// Mengisi clipboard dengan salinan ini, atau yang terakhir, lalu menempelnya di jendela itu.
    Paste { hash: Option<String>, target: isize },
    Copy(String),
    Pin(String),
    Remove(String),
    Clear,
    /// Menyimpan selama sekian hari.
    Keep(u32),
    /// Menyiapkan gambar kecil yang muat di ukuran ini.
    Picture(String, (u32, u32)),
}

#[derive(Default)]
pub struct Shared {
    /// Dari yang terbaru.
    pub clips: Arc<Vec<Clip>>,
    /// Gambar kecil yang sudah jadi. `None` berarti filenya tidak bisa dibaca.
    pub pictures: HashMap<String, Option<Arc<Picture>>>,
    /// Perubahan terakhir tidak bisa ditulis ke disk.
    pub failed: bool,
}

pub type Board = Arc<Mutex<Shared>>;

/// Perekamannya berhenti saat ini dibuang. Riwayat di disk tetap ada.
#[derive(Clone)]
pub struct Recorder(Sender<Job>);

impl Recorder {
    pub fn start(folder: PathBuf, days: u32, board: Board) -> Self {
        let (sender, inbox) = channel();
        std::thread::spawn(move || run(folder, days, &board, &inbox));
        Self(sender)
    }

    pub fn send(&self, job: Job) {
        let _ = self.0.send(job);
    }

    /// Ujung penerimanya, untuk memeriksa apa yang diminta pop-up.
    #[cfg(test)]
    pub fn fake() -> (Self, Receiver<Job>) {
        let (sender, inbox) = channel();
        (Self(sender), inbox)
    }
}

struct Worker<'a> {
    store: Store,
    board: &'a Mutex<Shared>,
    days: u32,
    /// Keadaan clipboard yang isinya sudah sama dengan salinan teratas.
    known: u32,
}

impl Worker<'_> {
    fn publish(&self, saved: std::io::Result<()>) {
        let mut shared = self.board.lock().unwrap();
        shared.clips = Arc::new(self.store.clips.clone());
        shared.failed = saved.is_err();
        drop(shared);
        platform::wake();
    }

    fn record(&mut self) {
        let sequence = system::sequence();
        if sequence == self.known {
            return;
        }
        // Jangan sampai ada yang terlewat hanya karena aplikasi lain sedang memegangnya.
        for _ in 0..PATIENCE {
            if let Ok(content) = system::read() {
                if let Some(content) = content {
                    let saved = self.store.add(&content, now());
                    self.known = sequence;
                    self.publish(saved);
                }
                return;
            }
        }
    }

    /// Mengisi clipboard, kecuali isinya memang sudah itu.
    fn fill(&mut self, hash: Option<String>) -> bool {
        let Some(newest) = self.store.clips.first().map(|c| c.hash.clone()) else { return false };
        let hash = hash.unwrap_or_else(|| newest.clone());
        // Dibiarkan kalau bisa, karena aslinya juga membawa huruf tebal dan warnanya.
        if hash == newest && self.known == system::sequence() {
            return true;
        }
        let Some(content) = self.store.content(&hash) else { return false };
        if !system::write(&content) {
            return false;
        }
        self.known = system::sequence();
        let saved = self.store.lift(&hash, now()).map(|_| ());
        self.publish(saved);
        true
    }

    fn work(&mut self, job: Job) {
        let saved = match job {
            Job::Changed => {
                std::thread::sleep(SETTLE);
                return self.record();
            }
            Job::Paste { hash, target } => {
                if self.fill(hash) {
                    system::press_paste(HWND(target as _));
                }
                return;
            }
            Job::Copy(hash) => {
                self.fill(Some(hash));
                return;
            }
            Job::Picture(hash, room) => {
                let png = match self.store.content(&hash) {
                    Some(system::Content::Image(png)) => Some(png),
                    _ => None,
                };
                let picture = png.and_then(|png| system::thumbnail(&png, room)).map(Arc::new);
                let mut shared = self.board.lock().unwrap();
                if shared.pictures.len() >= PICTURES {
                    shared.pictures.clear();
                }
                shared.pictures.insert(hash, picture);
                drop(shared);
                return platform::wake();
            }
            Job::Pin(hash) => self.store.pin(&hash),
            Job::Remove(hash) => self.store.remove(&hash),
            Job::Clear => self.store.clear(),
            Job::Keep(days) => {
                self.days = days;
                self.store.expire(days, now())
            }
        };
        self.publish(saved);
    }
}

fn run(folder: PathBuf, days: u32, board: &Mutex<Shared>, inbox: &Receiver<Job>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let mut worker = Worker { store: Store::open(folder), board, days, known: 0 };
    let saved = worker.store.expire(days, now());
    worker.publish(saved);
    // Yang disalin sebelum perekam menyala ikut dicatat.
    worker.record();
    loop {
        match inbox.recv_timeout(TIDY) {
            Ok(job) => worker.work(job),
            Err(RecvTimeoutError::Timeout) => {
                let count = worker.store.clips.len();
                let saved = worker.store.expire(worker.days, now());
                if worker.store.clips.len() != count {
                    worker.publish(saved);
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    *board.lock().unwrap() = Shared::default();
}
