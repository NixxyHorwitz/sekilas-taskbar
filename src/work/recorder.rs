//! Perekam sesi kerja: satu thread yang hidup hanya selama Mode Kerja berjalan.

use super::{AWAY, Session, journal};
use crate::config::{Config, WorkConfig};
use crate::desk::{self, Desk};
use crate::modules::guard::friendly;
use crate::modules::privacy::Watcher;
use crate::modules::stats::Traffic;
use crate::platform;
use crate::store::{Notebook, Task, now};
use crate::when::Repeat;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const BEAT: Duration = Duration::from_secs(1);
/// Di baterai, jendela yang sedang dipakai cukup dilihat tiap dua detik.
const SLOW_BEAT: Duration = Duration::from_secs(2);
/// Denyut yang telat lebih dari ini berarti laptopnya tidur.
const ASLEEP: u32 = 30;
/// Sesi yang lebih pendek dari ini tidak disimpan, karena mungkin salah klik.
const SHORTEST: u32 = 60;
const FILES: usize = 100;

/// Menghitung waktu tiap aplikasi dari contoh yang datang berkala.
#[derive(Default)]
struct Tally {
    session: Session,
    front: String,
    /// Waktu yang belum jelas: dihitung kerja kalau pengguna menyentuh lagi, atau pergi kalau tidak.
    unsure: Vec<(String, u32)>,
    gone: bool,
    /// Detik pergi yang paling akhir, yang tidak ikut kalau sesinya ditutup sekarang.
    trailing: u32,
    streak: u32,
    /// Isi menit yang sedang berjalan.
    minute: Vec<(String, u32)>,
}

impl Tally {
    fn new(start: i64) -> Self {
        Self { session: Session { start, end: start, ..Session::default() }, ..Self::default() }
    }

    fn worked(&mut self, app: &str, seconds: u32) {
        self.session.active += seconds;
        self.streak += seconds;
        self.session.stretch = self.session.stretch.max(self.streak);
        self.session.app(app).seconds += seconds;
        self.draw(app, seconds);
        self.trailing = 0;
    }

    fn left(&mut self, seconds: u32) {
        self.session.away += seconds;
        self.trailing += seconds;
        self.streak = 0;
        self.draw(AWAY, seconds);
        if !std::mem::replace(&mut self.gone, true) {
            self.session.breaks += 1;
        }
    }

    /// Menyambung garis waktu, semenit demi semenit, dengan yang paling lama di menit itu.
    fn draw(&mut self, name: &str, mut seconds: u32) {
        while seconds > 0 {
            let filled: u32 = self.minute.iter().map(|m| m.1).sum();
            let part = seconds.min(60 - filled);
            match self.minute.iter_mut().find(|m| m.0 == name) {
                Some(same) => same.1 += part,
                None => self.minute.push((name.into(), part)),
            }
            seconds -= part;
            if filled + part == 60 {
                let most = self.minute.drain(..).max_by_key(|m| m.1).unwrap_or_default();
                self.session.mark(&most.0, 1);
            }
        }
    }

    /// `idle` adalah lama tanpa sentuhan, dan `excused` berarti diamnya dimaklumi.
    fn sample(&mut self, seconds: u32, app: &str, idle: u32, limit: u32, excused: bool) {
        if app != self.front && !app.is_empty() {
            self.session.app(app).opened += 1;
            self.session.switches += u32::from(!self.front.is_empty());
            self.front = app.into();
        }
        let app = self.front.clone();
        if seconds > ASLEEP {
            self.settle();
            return self.left(seconds);
        }
        if idle <= seconds + 1 || excused {
            self.settle();
            self.gone = false;
            self.worked(&app, seconds);
        } else if self.gone {
            self.left(seconds);
        } else {
            match self.unsure.last_mut() {
                Some((last, time)) if *last == app => *time += seconds,
                _ => self.unsure.push((app, seconds)),
            }
            if idle >= limit {
                let total = self.unsure.drain(..).map(|u| u.1).sum();
                self.left(total);
            }
        }
    }

    /// Waktu yang belum jelas ternyata kerja.
    fn settle(&mut self) {
        for (app, seconds) in std::mem::take(&mut self.unsure) {
            self.worked(&app, seconds);
        }
    }

    /// Sesi yang sudah rapi kalau ditutup pada menit `now`.
    fn closed(&self, now: i64) -> Session {
        let mut end = Self { session: self.session.clone(), unsure: self.unsure.clone(), minute: self.minute.clone(), streak: self.streak, ..Self::default() };
        end.settle();
        let mut session = end.session;
        // Pergi yang paling akhir bukan bagian dari sesinya.
        let trailing = if self.gone { self.trailing } else { 0 };
        session.away -= trailing.min(session.away);
        if trailing > 0 {
            session.breaks -= 1;
            if session.line.last().is_some_and(|l| l.0 == AWAY) {
                session.line.pop();
            }
        }
        session.end = (now - i64::from(trailing / 60)).max(session.start);
        session
    }
}

/// Commit baru di reflog sebuah proyek, sejak detik `since` UTC.
fn commits(log: &str, since: u64) -> u32 {
    let fresh = |line: &str| {
        let (head, action) = line.split_once('\t')?;
        let time: u64 = head.rsplit(' ').nth(1)?.parse().ok()?;
        (time >= since && action.starts_with("commit")).then_some(())
    };
    log.lines().rev().take(2000).filter_map(fresh).count() as u32
}

/// Proyek git di folder itu sendiri atau satu tingkat di dalamnya.
fn projects(folder: &str) -> Vec<PathBuf> {
    let root = PathBuf::from(folder.trim());
    let inside = std::fs::read_dir(&root).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.is_dir());
    [root.clone()].into_iter().chain(inside).filter(|p| p.join(".git\\logs\\HEAD").exists()).collect()
}

/// File yang selesai diunduh sejak `since`.
fn downloaded(folder: &Path, since: SystemTime) -> Vec<String> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let fresh = files.filter(|f| f.metadata().is_ok_and(|m| m.is_file() && m.created().is_ok_and(|t| t >= since)));
    let names = fresh.map(|f| f.file_name().to_string_lossy().into_owned());
    let whole = |name: &String| {
        let name = name.to_lowercase();
        name != "desktop.ini" && ![".crdownload", ".part", ".tmp", ".download", ".partial"].iter().any(|e| name.ends_with(e))
    };
    names.filter(whole).take(FILES).collect()
}

/// Tugas yang selesai di antara dua keadaan daftar.
fn finished(before: &Notebook, after: &Notebook) -> Vec<String> {
    let was = |task: &Task| before.tasks.iter().find(|t| t.text == task.text && !t.done);
    let done = |task: &&Task| {
        was(task).is_some_and(|old| task.done || task.repeat != Repeat::Never && task.due() > old.due())
    };
    after.tasks.iter().filter(done).map(|t| t.text.clone()).collect()
}

enum Order {
    Stop,
    Settings(WorkConfig, u32, [bool; 2]),
}

/// Sesi yang sedang berjalan, dilihat juga oleh tombol dan pop-upnya.
pub type Live = Arc<Mutex<Option<Session>>>;

pub struct Recorder {
    orders: Sender<Order>,
    sent: (WorkConfig, u32, [bool; 2]),
}

fn settings(cfg: &Config) -> (WorkConfig, u32, [bool; 2]) {
    let p = &cfg.pomodoro;
    (cfg.work.clone(), p.idle_minutes * 60, [p.allow_video, p.allow_meeting])
}

impl Recorder {
    /// Mulai merekam. `live` kosong lagi setelah sesinya ditutup.
    pub fn start(cfg: &Config, desk: Desk, live: Live, folder: PathBuf) -> Self {
        let (orders, inbox) = channel();
        let sent = settings(cfg);
        let start = now();
        *live.lock().unwrap() = Some(Session { start, end: start, ..Session::default() });
        let first = sent.clone();
        std::thread::spawn(move || run(first, &desk, &live, &folder, &inbox));
        Self { orders, sent }
    }

    pub fn configure(&mut self, cfg: &Config) {
        let new = settings(cfg);
        if new != self.sent {
            let _ = self.orders.send(Order::Settings(new.0.clone(), new.1, new.2));
            self.sent = new;
        }
    }

    pub fn stop(&self) {
        let _ = self.orders.send(Order::Stop);
    }
}

/// Aplikasi di depan. Namanya hanya dicari saat jendelanya berganti.
#[derive(Default)]
struct Front {
    window: isize,
    app: String,
}

impl Front {
    fn look(&mut self) -> (String, HWND) {
        let window = unsafe { GetForegroundWindow() };
        if window.0 as isize != self.window {
            self.window = window.0 as isize;
            let app = platform::app_of(window).unwrap_or_default();
            // Membuka pop-up Sekilas tidak dianggap pindah aplikasi.
            self.app = if app.eq_ignore_ascii_case("sekilas") { String::new() } else { friendly(&app) };
        }
        (self.app.clone(), window)
    }
}

fn run((mut work, mut limit, mut allow): (WorkConfig, u32, [bool; 2]), desk: &Desk, live: &Live, folder: &Path, inbox: &Receiver<Order>) {
    let mut tally = Tally::new(now());
    let (began, since) = (desk.lock().unwrap().clone(), SystemTime::now());
    let since_seconds = since.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let (mut traffic, mut front, mut meeting) = (Traffic::default(), Front::default(), 0);
    traffic.moved();
    let watcher = Watcher::shared();
    let mut book = Notebook::load().unwrap_or_default();
    let mut spent: HashMap<String, u32> = book.tasks.iter().map(|t| (t.text.clone(), t.focus)).collect();
    let (mut seen, mut excused, mut carried) = (Instant::now(), (false, Instant::now()), 0);
    let (mut beats, mut saved) = (0u32, Instant::now());
    loop {
        let stop = match inbox.recv_timeout(if platform::lean() { SLOW_BEAT } else { BEAT }) {
            Ok(Order::Settings(new, seconds, kinds)) => {
                (work, limit, allow) = (new, seconds, kinds);
                continue;
            }
            Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => true,
            Err(RecvTimeoutError::Timeout) => false,
        };
        beats += 1;
        // Sisa di bawah sedetik dibawa ke denyut berikutnya.
        let passed = seen.elapsed().as_millis() as u64 + carried;
        seen = Instant::now();
        let seconds = (passed / 1000) as u32;
        carried = passed % 1000;
        let idle = desk::idle().as_secs() as u32;
        let microphone = watcher.as_ref().is_some_and(|w| w.microphone());
        if idle >= limit.min(60) {
            if excused.1.elapsed() > Duration::from_secs(10) || !excused.0 && idle >= limit {
                excused = (allow[0] && desk::watching() || allow[1] && microphone, Instant::now());
            }
        } else {
            excused.0 = false;
        }
        let (app, window) = front.look();
        if seconds > 0 {
            tally.sample(seconds, &app, idle, limit, excused.0);
            meeting += if microphone { seconds } else { 0 };
            if work.titles && !tally.gone && !app.is_empty() {
                let title = platform::title_of(window);
                if !title.is_empty() {
                    *tally.session.titles.entry(title).or_default() += seconds;
                }
            }
        }
        if stop || beats % 5 == 0 {
            if let Some((_, down, up)) = traffic.moved() {
                (tally.session.down, tally.session.up) = (tally.session.down + down, tally.session.up + up);
            }
        }
        let gave_up = tally.gone && tally.trailing >= work.stop_after * 60;
        let ends = stop || gave_up;
        if ends || saved.elapsed() >= Duration::from_secs(60) || beats == 1 {
            if let Ok(new) = Notebook::load() {
                tally.session.finished.extend(finished(&book, &new));
                for task in &new.tasks {
                    let before = spent.entry(task.text.clone()).or_default();
                    if task.focus > *before {
                        *tally.session.tasks.entry(task.text.clone()).or_default() += task.focus - *before;
                    }
                    *before = task.focus;
                }
                book = new;
            }
            // Kedua daftar ini perlu membaca folder, jadi lebih jarang.
            if ends || beats % 300 == 0 {
                tally.session.downloads = platform::downloads().map_or(Vec::new(), |f| downloaded(&f, since));
                let found = work.folders.iter().filter(|f| !f.trim().is_empty()).flat_map(|f| projects(f));
                let counted = found.map(|p| {
                    let log = std::fs::read(p.join(".git\\logs\\HEAD")).unwrap_or_default();
                    (p.file_name().unwrap_or_default().to_string_lossy().into_owned(), commits(&String::from_utf8_lossy(&log), since_seconds))
                });
                tally.session.commits = counted.filter(|c| c.1 > 0).collect();
            }
        }
        {
            let bench = desk.lock().unwrap();
            tally.session.focus = (bench.focused - began.focused).max(0) as u32;
            tally.session.rounds = bench.rounds - began.rounds;
            tally.session.blocked = bench.blocked - began.blocked;
        }
        tally.session.meeting = meeting;
        let session = tally.closed(now());
        if ends || saved.elapsed() >= Duration::from_secs(60) {
            saved = Instant::now();
            if session.active >= SHORTEST {
                let _ = journal::keep(folder, &session);
            }
        }
        if ends {
            *live.lock().unwrap() = None;
            platform::wake();
            return;
        }
        *live.lock().unwrap() = Some(session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Satu contoh per detik: nama aplikasi dan apakah ada sentuhan.
    fn play(tally: &mut Tally, idle: &mut u32, app: &str, seconds: u32, touched: bool) {
        for _ in 0..seconds {
            *idle = if touched { 0 } else { *idle + 1 };
            tally.sample(1, app, *idle, 300, false);
        }
    }

    #[test]
    fn idle_time_is_not_work() {
        let (mut tally, mut idle) = (Tally::new(1000), 0);
        play(&mut tally, &mut idle, "Code", 600, true);
        // Membaca empat menit tanpa menyentuh apa pun masih dihitung.
        play(&mut tally, &mut idle, "Chrome", 240, false);
        play(&mut tally, &mut idle, "Chrome", 60, true);
        assert_eq!((tally.session.active, tally.session.away, tally.session.switches), (900, 0, 1));
        // Pergi sepuluh menit tidak, termasuk lima menit sebelum ketahuan.
        play(&mut tally, &mut idle, "Chrome", 600, false);
        let now = tally.closed(1025);
        assert_eq!((now.active, now.away, now.breaks, now.end), (902, 0, 0, 1016));
        play(&mut tally, &mut idle, "Code", 120, true);
        let all = tally.closed(1027);
        assert_eq!((all.active, all.away, all.breaks, all.stretch, all.end), (1022, 598, 1, 902, 1027));
        let of = |name: &str| all.apps.iter().find(|a| a.name == name).map(|a| (a.seconds, a.opened));
        assert_eq!((of("Code"), of("Chrome")), (Some((720, 2)), Some((302, 1))));
        assert_eq!(all.line, [("Code".into(), 10), ("Chrome".into(), 5), (AWAY.into(), 10), ("Code".into(), 2)]);
    }

    #[test]
    fn sleeping_and_meetings_are_told_apart() {
        let mut tally = Tally::new(0);
        tally.sample(1, "Zoom", 0, 300, false);
        for k in 0..1200 {
            tally.sample(1, "Zoom", k, 300, true);
        }
        assert_eq!((tally.session.active, tally.session.away), (1201, 0));
        // Laptop ditutup dua jam.
        tally.sample(7200, "Zoom", 0, 300, false);
        tally.sample(1, "Zoom", 0, 300, false);
        let all = tally.closed(200);
        assert_eq!((all.active, all.away, all.breaks), (1202, 7200, 1));
    }

    #[test]
    fn results_are_found() {
        let log = "a b Nama Panjang <a@b.c> 1000 +0700\tcommit: lama\na b N <a@b.c> 2000 +0700\tcommit: baru\na b N <a@b.c> 2100 +0700\tcheckout: moving\na b N <a@b.c> 2200 +0700\tcommit (amend): lagi\nrusak";
        assert_eq!(commits(log, 1500), 2);
        let mut before = Notebook::default();
        for text in ["a", "b", "tiap hari jam 7 pagi minum obat"] {
            before.add_written(text, 20_820 * 1440);
        }
        let mut after = before.clone();
        after.toggle_task(0, 20_820 * 1440);
        after.toggle_task(1, 20_820 * 1440 + 600);
        assert_eq!(finished(&before, &after), ["minum obat", "a"]);
        assert!(finished(&after, &after).is_empty());
    }
}
