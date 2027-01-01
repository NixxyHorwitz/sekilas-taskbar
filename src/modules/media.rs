//! Lagu yang sedang diputar beserta kontrolnya.
//!
//! Memakai sesi media milik Windows, jadi jalan dengan Spotify, YouTube di browser,
//! dan pemutar lain yang muncul di flyout volume. Windows memberi tahu setiap ada
//! perubahan, sehingga thread ini tidur selama lagunya tidak berganti.

use super::{Clicked, Detail, Element, Mark, MenuEntry, Module, NOTHING, Notice, Style};
use crate::config::Config;
use crate::cover::{self, Cover};
use crate::lyrics::{self, Lyrics, Song};
use crate::{platform, web};
use crate::popup::Panel;
use crate::popup::media::MediaPanel;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::{AsyncStatus, EventRegistrationToken, IAsyncOperation, TypedEventHandler};
use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::{Result, RuntimeType};

pub const TOGGLE: u32 = 0;
pub const PREVIOUS: u32 = 1;
pub const NEXT: u32 = 2;
/// Membuka pop-up detail lagu.
const OPEN: u32 = 3;
pub const SHUFFLE: u32 = 4;
pub const REPEAT: u32 = 5;
/// Pindah ke pemutar lain yang sedang terbuka.
pub const SOURCE: u32 = 6;
/// Membuka jendela pemutarnya.
pub const PLAYER: u32 = 7;
/// Perintah di atas ini berarti "lompat ke bagian lagu ke-(perintah - SEEK)".
pub const SEEK: u32 = 1000;
pub const SEEK_STEPS: u32 = 200;

/// Lagu yang dijeda selama ini cukup ditampilkan ringkas.
const REST_AFTER: Duration = Duration::from_secs(60);
/// Batas menunggu pemutar menuruti sebuah perintah.
const PATIENCE: Duration = Duration::from_millis(1500);
/// Lama keterangan masalah ditampilkan.
const TROUBLE_FOR: Duration = Duration::from_secs(12);
/// Panjang lagu baru dilaporkan pemutar sesaat setelah judulnya berganti.
const SETTLE: Duration = Duration::from_millis(1500);
/// Lagu terakhir yang liriknya masih diingat.
const KEPT_LYRICS: usize = 30;
/// Judul boleh sesempit pilihan pengguna, tapi sebaris lirik butuh tempat minimal segini.
const LYRIC_WIDTH: i32 = 220;

pub const STYLES: &[Style] = &[
    ("kartu", "Kartu"),
    ("piringan", "Piringan"),
    ("ekualizer", "Ekualizer"),
    ("teks", "Judul saja"),
    ("kontrol", "Tombol saja"),
    ("lirik", "Lirik"),
];

/// Kenapa sebuah tombol tidak berpengaruh. Windows sendiri selalu melaporkan berhasil.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    /// Pemutarnya tidak menanggapi sama sekali.
    Stuck,
    /// Pemutarnya jalan, tapi tidak mau melakukan yang ini.
    Refused,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// Sejak kapan dijeda.
    paused: Option<Instant>,
    pub cover: Option<Arc<Cover>>,
    pub clock: Option<Clock>,
    /// `None` kalau pemutarnya tidak mendukung.
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub seekable: bool,
    /// Tombol sebelumnya, putar atau jeda, dan berikutnya yang sedang berlaku.
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    /// Id aplikasi pemutarnya.
    app: String,
    /// Jumlah pemutar yang sedang terbuka.
    pub sources: usize,
    pub trouble: Option<Trouble>,
    pub lyrics: Option<Arc<Lyrics>>,
}

impl Track {
    /// Mengubah tampilan seolah perintahnya sudah dituruti, supaya tombolnya langsung menanggapi.
    pub fn expect(&mut self, command: u32) {
        let now = Instant::now();
        let position = self.clock.map(|c| c.position(self.playing, now));
        match command {
            TOGGLE if self.toggle => {
                self.playing = !self.playing;
                self.place(position, now);
            }
            SHUFFLE => self.shuffle = self.shuffle.map(|on| !on),
            REPEAT => self.repeat = self.repeat.map(next_repeat),
            SEEK.. => self.place(self.clock.map(|c| c.length * (command - SEEK) / SEEK_STEPS), now),
            _ => {}
        }
    }

    /// Menaruh jarum lagu di `position`.
    fn place(&mut self, position: Option<Duration>, now: Instant) {
        if let (Some(clock), Some(position)) = (&mut self.clock, position) {
            (clock.position, clock.read_at) = (position.min(clock.length), now);
        }
    }

    /// Lompat ke `position`, misalnya ke baris lirik yang diklik.
    pub fn jump(&mut self, position: Duration) {
        self.place(Some(position), Instant::now());
    }

    pub fn position(&self) -> Option<Duration> {
        self.clock.map(|c| c.position(self.playing, Instant::now()))
    }

    /// Browser memutar apa saja, jadi judulnya tidak dikirim ke mana pun tanpa diminta.
    fn from_browser(&self) -> bool {
        const BROWSERS: [&str; 8] = ["chrome", "msedge", "firefox", "308046b0af4a39cb", "brave", "opera", "vivaldi", "zen"];
        let app = self.app.to_lowercase();
        BROWSERS.iter().any(|b| app.contains(b))
    }

    pub fn player(&self) -> String {
        app_name(&self.app)
    }

    pub fn can_open(&self) -> bool {
        opener(&self.app).is_some()
    }

    pub fn open(&self) {
        if let Some((program, arguments)) = opener(&self.app) {
            platform::open(&program, &arguments);
        }
    }

    pub fn complaint(&self) -> Option<String> {
        Some(match self.trouble? {
            Trouble::Stuck => format!("{} tidak merespons", self.player()),
            Trouble::Refused => format!("{} tidak mengizinkan", self.player()),
        })
    }
}

pub type Shared = Arc<Mutex<Option<Track>>>;

/// Posisi lagu yang bisa dihitung sendiri tanpa terus bertanya ke pemutarnya.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    position: Duration,
    pub length: Duration,
    read_at: Instant,
}

impl Clock {
    pub fn position(&self, playing: bool, now: Instant) -> Duration {
        let since = if playing { now.saturating_duration_since(self.read_at) } else { Duration::ZERO };
        (self.position + since).min(self.length)
    }

    pub fn progress(&self, playing: bool, now: Instant) -> f32 {
        let share = self.position(playing, now).as_secs_f32() / self.length.as_secs_f32();
        // Dibulatkan supaya widget tidak digambar ulang untuk gerakan yang tidak terlihat.
        (share.clamp(0.0, 1.0) * 120.0).round() / 120.0
    }
}

pub enum Message {
    Command(u32),
    /// Lompat ke bagian lagu ini.
    Jump(Duration),
    /// Lirik dipakai, dan apakah video di browser juga dicarikan.
    Lyrics(bool, bool),
    /// Jawaban pencarian lirik. `Err` berarti internetnya sedang bermasalah.
    Found(Song, std::result::Result<Option<Arc<Lyrics>>, ()>),
    SessionChanged,
    /// Judul atau sampul berganti.
    TrackChanged,
    /// Jeda, lanjut, atau posisi lagu dipindah.
    PlaybackChanged,
}

#[derive(Default)]
pub struct Media {
    track: Shared,
    /// Kosong sampai modul ini pertama kali ditampilkan.
    worker: Option<Sender<Message>>,
    /// Pilihan lirik yang terakhir dikirim ke thread-nya.
    lyrics: (bool, bool),
}

fn next_repeat(mode: Repeat) -> Repeat {
    match mode {
        Repeat::None => Repeat::List,
        Repeat::List => Repeat::Track,
        _ => Repeat::None,
    }
}

/// Mengirim perintah ke pemutar, dan langsung memperlihatkan hasil yang diharapkan. Kalau
/// pemutarnya menolak, tampilannya dikembalikan oleh [`run`].
pub fn command(shared: &Shared, worker: &Sender<Message>, message: Message) {
    if let Some(track) = &mut *shared.lock().unwrap() {
        match message {
            Message::Command(command) => track.expect(command),
            Message::Jump(position) => track.jump(position),
            _ => {}
        }
    }
    let _ = worker.send(message);
}

/// Perintah yang sudah dikirim tapi belum terlihat hasilnya.
struct Pending {
    command: u32,
    before: Track,
    /// Keadaan kalau perintahnya dituruti. Ini yang tampil selama menunggu.
    wanted: Track,
    until: Instant,
    /// Untuk jeda dan putar: perintah yang lebih tegas sudah dicoba juga.
    insisted: bool,
}

impl Pending {
    /// Apakah pemutarnya sudah menuruti perintahnya.
    fn obeyed(&self, now: &Track) -> bool {
        let before = &self.before;
        match self.command {
            SHUFFLE => now.shuffle != before.shuffle,
            REPEAT => now.repeat != before.repeat,
            TOGGLE => now.playing == self.wanted.playing,
            _ => {
                let jumped = match (&before.clock, &now.clock) {
                    (Some(old), Some(new)) => {
                        let at = Instant::now();
                        old.position(before.playing, at).abs_diff(new.position(now.playing, at)) > Duration::from_secs(1)
                    }
                    // Tanpa posisi lagu, tidak ada yang bisa dibandingkan.
                    _ => true,
                };
                jumped || now.title != before.title || now.playing != before.playing
            }
        }
    }

    /// Memasang hasil yang diharapkan di atas bacaan terakhir.
    fn preview(&self, track: &mut Track) {
        let wanted = &self.wanted;
        match self.command {
            TOGGLE => (track.playing, track.clock) = (wanted.playing, wanted.clock),
            SHUFFLE => track.shuffle = wanted.shuffle,
            REPEAT => track.repeat = wanted.repeat,
            SEEK.. => track.clock = wanted.clock,
            _ => {}
        }
    }
}

/// Lirik lagu yang sedang diputar, dan yang baru saja diputar.
#[derive(Default)]
struct Singer {
    on: bool,
    browsers: bool,
    /// Judul dan penyanyi yang sedang diikuti, dan kapan liriknya boleh dicari.
    song: Option<(String, String)>,
    ask_at: Option<Instant>,
    known: VecDeque<((String, String), Option<Arc<Lyrics>>)>,
}

impl Singer {
    /// Lirik untuk `track`, kalau sudah ada. Kalau belum, pencariannya dijadwalkan.
    fn follow(&mut self, track: &Track, now: Instant) -> Option<Arc<Lyrics>> {
        if !self.on || track.artist.is_empty() || track.from_browser() && !self.browsers {
            (self.song, self.ask_at) = (None, None);
            return None;
        }
        let song = (track.title.clone(), track.artist.clone());
        let known = self.known.iter().find(|(s, _)| *s == song).map(|(_, lyrics)| lyrics.clone());
        if known.is_some() {
            self.ask_at = None;
        } else if self.song.as_ref() != Some(&song) {
            self.ask_at = Some(now + SETTLE);
        }
        self.song = Some(song);
        known.flatten()
    }

    /// Yang perlu dicari sekarang.
    fn request(&mut self, track: &Track, now: Instant) -> Option<Song> {
        self.ask_at.take_if(|at| *at <= now)?;
        let seconds = track.clock.map(|c| (c.length.as_secs_f64()).round() as u64);
        Some(Song { title: track.title.clone(), artist: track.artist.clone(), album: track.album.clone(), seconds })
    }

    fn answer(&mut self, song: Song, lyrics: std::result::Result<Option<Arc<Lyrics>>, ()>, now: Instant) {
        let key = (song.title, song.artist);
        match lyrics {
            Ok(lyrics) => {
                self.known.push_back((key, lyrics));
                if self.known.len() > KEPT_LYRICS {
                    self.known.pop_front();
                }
            }
            Err(()) if self.song.as_ref() == Some(&key) => self.ask_at = Some(now + Duration::from_secs(30)),
            Err(()) => {}
        }
    }
}

fn run(shared: &Mutex<Option<Track>>, sender: &Sender<Message>, inbox: &Receiver<Message>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let manager = loop {
        match connect(sender) {
            Ok(manager) => break manager,
            Err(_) => std::thread::sleep(Duration::from_secs(30)),
        }
    };
    // Uji otomatis memakai pemutarnya sendiri, bukan pemutar pengguna.
    let mut chosen = std::env::var("SEKILAS_UJI_PEMUTAR").ok().filter(|_| cfg!(debug_assertions));
    let mut watched = Watched::pick(&manager, chosen.as_deref(), sender);
    let (mut cover, mut cover_stale) = (None, true);
    let mut pending: Option<Pending> = None;
    let mut trouble: Option<(Trouble, Instant)> = None;
    let mut singer = Singer::default();
    'read: loop {
        // Gagal berarti tidak ada pemutar aktif, jadi modul disembunyikan.
        let session = watched.as_ref().map(|w| &w.session);
        if std::mem::take(&mut cover_stale) {
            cover = session.and_then(|s| read_cover(s).ok()).map(Arc::new);
        }
        let mut track = session.and_then(|s| read(s, cover.clone()).ok()).filter(|t| !t.title.is_empty());
        let real = track.clone();
        if let Some(track) = &mut track {
            track.sources = apps(&manager).len();
            match &mut pending {
                Some(p) if p.obeyed(track) => (pending, trouble) = (None, None),
                Some(p) if Instant::now() > p.until => {
                    // Sebagian pemutar mengabaikan tombol gabungan, tapi menuruti yang tegas.
                    if p.command == TOGGLE && !p.insisted {
                        (p.insisted, p.until) = (true, Instant::now() + PATIENCE);
                        let _ = session.map(|s| insist(s, p.wanted.playing));
                    } else {
                        let kind = if matches!(p.command, SHUFFLE | REPEAT) { Trouble::Refused } else { Trouble::Stuck };
                        trouble = Some((kind, Instant::now() + TROUBLE_FOR));
                        pending = None;
                    }
                }
                _ => {}
            }
            trouble = trouble.filter(|(_, until)| Instant::now() < *until);
            track.trouble = trouble.map(|t| t.0);
            if let Some(pending) = &pending {
                pending.preview(track);
            }
            track.lyrics = singer.follow(track, Instant::now());
        } else {
            pending = None;
        }
        let changed = {
            let mut known = shared.lock().unwrap();
            if let Some(track) = track.as_mut().filter(|t| !t.playing) {
                track.paused = known.as_ref().and_then(|t| t.paused).or(Some(Instant::now()));
            }
            let changed = *known != track;
            *known = track;
            changed
        };
        if changed {
            platform::wake();
        }

        // Selain menunggu kabar, thread ini bangun tepat saat baris liriknya berganti.
        let read_again = match (&pending, trouble) {
            (None, None) => None,
            (waiting, _) => Some(Instant::now() + Duration::from_millis(if waiting.is_some() { 150 } else { 1000 })),
        };
        let first = loop {
            let (now, shown) = (Instant::now(), shared.lock().unwrap().clone());
            if let Some(song) = shown.as_ref().and_then(|t| singer.request(t, now)) {
                let back = sender.clone();
                web::ask(move || {
                    let found = lyrics::fetch(&song).map(|l| l.map(Arc::new));
                    let _ = back.send(Message::Found(song, found));
                });
            }
            let sung = shown.filter(|t| t.playing && !platform::unseen());
            let line = sung.and_then(|t| Some(now + t.lyrics.as_ref()?.until_next(t.position()?)?));
            let Some(until) = [read_again, singer.ask_at, line].into_iter().flatten().min() else { break inbox.recv().ok() };
            match inbox.recv_timeout(until.saturating_duration_since(now) + Duration::from_millis(1)) {
                Err(RecvTimeoutError::Timeout) if read_again.is_some_and(|at| Instant::now() >= at) => continue 'read,
                Err(RecvTimeoutError::Timeout) => platform::wake(),
                message => break message.ok(),
            }
        };
        let Some(first) = first else { return };
        // Pergantian lagu mengirim beberapa kejadian sekaligus, jadi cukup dibaca sekali.
        // Tombol tidak boleh ikut menunggu.
        if !matches!(first, Message::Command(_) | Message::Jump(_)) {
            std::thread::sleep(Duration::from_millis(60));
        }
        for message in std::iter::once(first).chain(inbox.try_iter()) {
            match message {
                Message::Command(SOURCE) => {
                    let apps = apps(&manager);
                    let at = watched.as_ref().and_then(|w| apps.iter().position(|a| *a == w.app)).map_or(0, |i| i + 1);
                    chosen = apps.get(at % apps.len().max(1)).cloned();
                    watched = Watched::pick(&manager, chosen.as_deref(), sender);
                    (cover_stale, pending, trouble) = (true, None, None);
                }
                message @ (Message::Command(_) | Message::Jump(_)) => {
                    let (Some(watched), Some(before)) = (&watched, &real) else { continue };
                    // Dua tekanan cepat berarti kembali ke keadaan semula, bukan dua kali jeda.
                    let mut wanted = pending.take().map_or_else(|| before.clone(), |p| p.wanted);
                    let (command, answered) = match message {
                        Message::Jump(position) => {
                            wanted.jump(position);
                            (SEEK, jump(&watched.session, position))
                        }
                        Message::Command(command) => {
                            wanted.expect(command);
                            (command, send(&watched.session, command))
                        }
                        _ => continue,
                    };
                    let patience = if answered.unwrap_or(false) { PATIENCE } else { Duration::from_millis(400) };
                    pending = Some(Pending { command, before: before.clone(), wanted, until: Instant::now() + patience, insisted: false });
                }
                Message::Lyrics(on, browsers) => (singer.on, singer.browsers) = (on, browsers),
                Message::Found(song, lyrics) => singer.answer(song, lyrics, Instant::now()),
                Message::SessionChanged => {
                    watched = Watched::pick(&manager, chosen.as_deref(), sender);
                    cover_stale = true;
                }
                Message::TrackChanged => cover_stale = true,
                Message::PlaybackChanged => {}
            }
        }
    }
}

/// Menunggu jawaban pemutar, tapi tidak selamanya: pemutar yang macet tidak pernah menjawab, dan
/// thread ini harus tetap bisa melayani tombol berikutnya.
fn wait<T: RuntimeType + 'static>(answer: Result<IAsyncOperation<T>>) -> Result<T> {
    let (answer, started) = (answer?, Instant::now());
    while answer.Status()? == AsyncStatus::Started {
        if started.elapsed() > Duration::from_secs(2) {
            let _ = answer.Cancel();
            return Err(E_FAIL.into());
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    answer.GetResults()
}

fn connect(sender: &Sender<Message>) -> Result<SessionManager> {
    let manager = wait(SessionManager::RequestAsync())?;
    let (current, list) = (sender.clone(), sender.clone());
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = current.send(Message::SessionChanged);
        Ok(())
    }))?;
    manager.SessionsChanged(&TypedEventHandler::new(move |_, _| {
        let _ = list.send(Message::SessionChanged);
        Ok(())
    }))?;
    Ok(manager)
}

/// Id semua pemutar yang sedang terbuka.
fn apps(manager: &SessionManager) -> Vec<String> {
    let Ok(sessions) = manager.GetSessions() else { return Vec::new() };
    sessions.into_iter().filter_map(|s| s.SourceAppUserModelId().ok()).map(|id| id.to_string()).collect()
}

/// Nama pemutar yang enak dibaca dari id aplikasinya.
fn app_name(id: &str) -> String {
    let known = [("spotify", "Spotify"), ("msedge", "Microsoft Edge"), ("chrome", "Chrome"), ("308046b0af4a39cb", "Firefox"),
        ("firefox", "Firefox"), ("zunemusic", "Media Player"), ("vlc", "VLC"), ("brave", "Brave"), ("opera", "Opera")];
    let lower = id.to_lowercase();
    if let Some((_, name)) = known.iter().find(|(key, _)| lower.contains(key)) {
        return name.to_string();
    }
    let name = id.split('!').next().unwrap_or(id).split('_').next().unwrap_or(id);
    let name = name.trim_end_matches(".exe").rsplit(['.', '\\']).next().unwrap_or(name);
    if name.is_empty() { "Pemutar".into() } else { name.into() }
}

/// Program dan argumen untuk membuka pemutarnya, kalau caranya diketahui.
fn opener(id: &str) -> Option<(String, String)> {
    if id.contains('!') {
        return Some(("explorer.exe".into(), format!("shell:AppsFolder\\{id}")));
    }
    id.to_lowercase().contains("spotify").then(|| ("spotify:".into(), String::new()))
}

/// Sesi yang sedang dipantau. Pendaftarannya dicabut saat pindah ke pemutar lain.
struct Watched {
    session: Session,
    app: String,
    tokens: Option<[EventRegistrationToken; 3]>,
}

impl Watched {
    /// Pemutar pilihan pengguna selama masih terbuka, kalau tidak yang dipilih Windows.
    fn pick(manager: &SessionManager, chosen: Option<&str>, sender: &Sender<Message>) -> Option<Self> {
        let app = |session: &Session| session.SourceAppUserModelId().map(|id| id.to_string()).unwrap_or_default();
        let wanted = chosen.and_then(|id| manager.GetSessions().ok()?.into_iter().find(|s| app(s) == id));
        let session = wanted.or_else(|| manager.GetCurrentSession().ok())?;
        let app = app(&session);
        let (properties, playback, timeline) = (sender.clone(), sender.clone(), sender.clone());
        let subscribe = || -> Result<_> {
            Ok([
                session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = properties.send(Message::TrackChanged);
                    Ok(())
                }))?,
                session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = playback.send(Message::PlaybackChanged);
                    Ok(())
                }))?,
                session.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = timeline.send(Message::PlaybackChanged);
                    Ok(())
                }))?,
            ])
        };
        let tokens = subscribe().ok();
        Some(Self { session, app, tokens })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        if let Some([properties, playback, timeline]) = self.tokens {
            let _ = self.session.RemoveMediaPropertiesChanged(properties);
            let _ = self.session.RemovePlaybackInfoChanged(playback);
            let _ = self.session.RemoveTimelinePropertiesChanged(timeline);
        }
    }
}

fn read_cover(session: &Session) -> Result<Cover> {
    let picture = wait(wait(session.TryGetMediaPropertiesAsync())?.Thumbnail()?.OpenReadAsync())?;
    let stream: IStream = unsafe { CreateStreamOverRandomAccessStream(&picture)? };
    cover::decode(&stream)
}

fn read_clock(session: &Session) -> Result<Option<Clock>> {
    let timeline = session.GetTimelineProperties()?;
    // Satuannya 100 nanodetik.
    let span = |ticks: i64| Duration::from_nanos(ticks.max(0) as u64 * 100);
    let (start, end) = (timeline.StartTime()?.Duration, timeline.EndTime()?.Duration);
    let now = unsafe { GetSystemTimeAsFileTime() };
    let now = (i64::from(now.dwHighDateTime) << 32) | i64::from(now.dwLowDateTime);
    let age = span(now - timeline.LastUpdatedTime()?.UniversalTime).min(span(end - start));
    Ok((end > start).then(|| Clock {
        position: span(timeline.Position().map_or(0, |p| p.Duration) - start),
        length: span(end - start),
        read_at: Instant::now().checked_sub(age).unwrap_or_else(Instant::now),
    }))
}

fn read(session: &Session, cover: Option<Arc<Cover>>) -> Result<Track> {
    let info = wait(session.TryGetMediaPropertiesAsync())?;
    let playback = session.GetPlaybackInfo()?;
    let controls = playback.Controls()?;
    let shuffles = controls.IsShuffleEnabled().unwrap_or(false);
    let repeats = controls.IsRepeatEnabled().unwrap_or(false);
    Ok(Track {
        title: info.Title()?.to_string(),
        artist: info.Artist()?.to_string(),
        album: info.AlbumTitle().map(|t| t.to_string()).unwrap_or_default(),
        playing: playback.PlaybackStatus()? == PlaybackStatus::Playing,
        paused: None,
        shuffle: shuffles.then(|| playback.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false)),
        repeat: repeats.then(|| playback.AutoRepeatMode().and_then(|v| v.Value()).unwrap_or(Repeat::None)),
        seekable: controls.IsPlaybackPositionEnabled().unwrap_or(false),
        previous: controls.IsPreviousEnabled().unwrap_or(true),
        toggle: [controls.IsPlayPauseToggleEnabled(), controls.IsPlayEnabled(), controls.IsPauseEnabled()]
            .into_iter()
            .any(|on| on.unwrap_or(true)),
        next: controls.IsNextEnabled().unwrap_or(true),
        app: session.SourceAppUserModelId()?.to_string(),
        sources: 1,
        trouble: None,
        lyrics: None,
        cover,
        clock: read_clock(session).ok().flatten(),
    })
}

fn insist(session: &Session, play: bool) -> Result<bool> {
    wait(if play { session.TryPlayAsync() } else { session.TryPauseAsync() })
}

fn jump(session: &Session, position: Duration) -> Result<bool> {
    let start = session.GetTimelineProperties()?.StartTime()?.Duration;
    wait(session.TryChangePlaybackPositionAsync(start + (position.as_nanos() / 100) as i64))
}

fn send(session: &Session, command: u32) -> Result<bool> {
    match command {
        PREVIOUS => wait(session.TrySkipPreviousAsync()),
        NEXT => wait(session.TrySkipNextAsync()),
        SHUFFLE => {
            let active = session.GetPlaybackInfo()?.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false);
            wait(session.TryChangeShuffleActiveAsync(!active))
        }
        REPEAT => {
            let mode = session.GetPlaybackInfo()?.AutoRepeatMode().and_then(|v| v.Value()).unwrap_or(Repeat::None);
            wait(session.TryChangeAutoRepeatModeAsync(next_repeat(mode)))
        }
        SEEK.. => {
            let timeline = session.GetTimelineProperties()?;
            let (start, end) = (timeline.StartTime()?.Duration, timeline.EndTime()?.Duration);
            let target = start + (end - start) * i64::from(command - SEEK) / i64::from(SEEK_STEPS);
            wait(session.TryChangePlaybackPositionAsync(target))
        }
        _ => wait(session.TryTogglePlayPauseAsync()),
    }
}

/// Tampilan sebuah lagu di taskbar.
pub fn show(track: Track, cfg: &Config, detail: Detail) -> Vec<Element> {
    let style = cfg.style("media");
    let media = &cfg.media;
    let mini = detail == Detail::Mini;
    let progress = track.clock.map(|c| c.progress(track.playing, Instant::now()));
    let subtitle = track.complaint().unwrap_or_else(|| track.artist.clone());
    let (style, max_width) = (if style == "lirik" && track.lyrics.is_none() { "teks" } else { style }, media.max_width);
    let text = match (&track.lyrics, track.position()) {
        (Some(lyrics), Some(position)) if track.trouble.is_none() => {
            let about = if track.artist.is_empty() { track.title.clone() } else { format!("{} · {}", track.title, track.artist) };
            let (line, below) = match (lyrics.now(position), lyrics.coming(position)) {
                (Some(line), Some(coming)) if style == "lirik" => (line.into(), coming.into()),
                (Some(line), _) => (line.into(), about),
                // Sebelum mulai bernyanyi, dan saat musiknya saja.
                _ => (track.title.clone(), track.artist.clone()),
            };
            Element::Lyric { line, below, max_width: max_width.max(LYRIC_WIDTH), action: OPEN }
        }
        _ => Element::Text { title: track.title.clone(), subtitle, max_width, action: OPEN },
    };
    // Tombol yang tidak berlaku digambar redup dan tidak bereaksi.
    let button = |glyph, on: bool, action| Element::Button { glyph, on, action: if on { action } else { NOTHING } };
    let previous = button('\u{E892}', track.previous, PREVIOUS);
    let toggle = button(if track.playing { '\u{E769}' } else { '\u{E768}' }, track.toggle, TOGGLE);
    let next = button('\u{E893}', track.next, NEXT);
    let disc = Element::Mark { mark: Mark::Disc { cover: track.cover.clone(), progress, playing: track.playing }, action: OPEN };
    let bars = Element::Mark { mark: Mark::Equalizer { playing: track.playing }, action: OPEN };
    let song = Element::Song {
        // Tampilan mini hanya cover, jadi tanpa cover yang tersisa adalah ikon musik.
        cover: if media.cover { Some(track.cover) } else { mini.then_some(None) },
        progress: progress.filter(|_| media.progress && !mini),
        card: media.card && !mini,
        playing: track.playing,
        action: OPEN,
    };
    match (style, detail) {
        ("piringan", Detail::Full) => vec![disc, text, previous, toggle, next],
        ("piringan", Detail::Compact) => vec![disc, text],
        ("piringan", Detail::Mini) => vec![disc],
        ("ekualizer", Detail::Full) => vec![bars, text, previous, toggle, next],
        ("ekualizer", Detail::Compact) => vec![bars, text],
        ("ekualizer", Detail::Mini) => vec![bars],
        ("teks", Detail::Full) => vec![text, toggle, next],
        ("teks", Detail::Compact) => vec![text],
        ("teks", Detail::Mini) => vec![Element::Icon { glyph: '\u{E8D6}', action: OPEN }],
        ("kontrol", Detail::Full) => vec![disc, previous, toggle, next],
        ("kontrol", Detail::Compact) => vec![disc, toggle],
        ("kontrol", Detail::Mini) => vec![toggle],
        ("lirik", Detail::Full) => vec![text, toggle],
        ("lirik", Detail::Compact) => vec![text],
        ("lirik", Detail::Mini) => vec![Element::Icon { glyph: '\u{E8D6}', action: OPEN }],
        (_, Detail::Full) => vec![song, text, previous, toggle, next],
        (_, Detail::Compact) => vec![song, text],
        (_, Detail::Mini) => vec![song],
    }
}

/// Lagu contoh untuk pratinjau saat tidak ada yang diputar.
pub fn example() -> Track {
    Track {
        title: "Judul lagu".into(),
        artist: "Penyanyi".into(),
        album: String::new(),
        playing: true,
        paused: None,
        cover: None,
        // Waktunya dibuat tetap supaya pratinjaunya tidak digambar terus.
        clock: Some(Clock { position: Duration::from_secs(80), length: Duration::from_secs(200), read_at: Instant::now() }),
        shuffle: None,
        repeat: None,
        seekable: false,
        previous: true,
        toggle: true,
        next: true,
        app: String::new(),
        sources: 1,
        trouble: None,
        lyrics: None,
    }
}

/// Lagu contoh lengkap dengan lirik contoh.
pub fn example_with_lyrics() -> Track {
    Track { lyrics: Some(Arc::new(Lyrics::example())), ..example() }
}

impl Module for Media {
    fn id(&self) -> &'static str {
        "media"
    }

    fn name(&self) -> &'static str {
        "Lagu"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        self.track.lock().unwrap().clone().map_or(Vec::new(), |track| show(track, cfg, detail))
    }

    fn rank(&self, cfg: &Config) -> u8 {
        let playing = self.track.lock().unwrap().as_ref().map(|t| t.playing);
        match playing {
            Some(true) => 40,
            Some(false) if !self.resting(cfg) => 13,
            _ => 0,
        }
    }

    fn styles(&self) -> &'static [Style] {
        STYLES
    }

    fn set_style(&self, key: &str, cfg: &mut Config) {
        cfg.styles.insert(self.id().into(), key.into());
        cfg.media.lyrics |= key == "lirik";
    }

    fn example(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        show(if cfg.media.lyrics { example_with_lyrics() } else { example() }, cfg, detail)
    }

    fn resting(&self, _cfg: &Config) -> bool {
        let track = self.track.lock().unwrap();
        track.as_ref().and_then(|t| t.paused).is_some_and(|since| since.elapsed() > REST_AFTER)
    }

    fn headline(&self, _cfg: &Config) -> Option<String> {
        self.track.lock().unwrap().as_ref().filter(|t| t.playing).map(|t| t.title.clone())
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if self.worker.is_none() && cfg.runs(self.id()) {
            let (sender, inbox) = channel();
            let (shared, own_sender) = (self.track.clone(), sender.clone());
            std::thread::spawn(move || run(&shared, &own_sender, &inbox));
            self.worker = Some(sender);
        }
        // Jendela pengaturan hanya butuh pratinjau, jadi tidak ikut bertanya ke internet.
        let lyrics = (cfg.media.lyrics && cfg.runs(self.id()) && !platform::is_settings(), cfg.media.lyrics_browser);
        if let Some(worker) = self.worker.as_ref().filter(|_| lyrics != self.lyrics) {
            let _ = worker.send(Message::Lyrics(lyrics.0, lyrics.1));
            self.lyrics = lyrics;
        }
        None
    }

    fn click(&mut self, action: u32, _cfg: &Config) -> Clicked {
        if action == OPEN {
            return Clicked::OpenPopup;
        }
        if action == NOTHING {
            return Clicked::Done;
        }
        if let Some(worker) = &self.worker {
            command(&self.track, worker, Message::Command(action));
        }
        Clicked::Done
    }

    fn popup(&self, _cfg: &Config) -> Option<Box<dyn Panel>> {
        Some(Box::new(MediaPanel::new(self.track.clone(), self.worker.clone()?)))
    }

    fn popup_on_hover(&self, action: u32, cfg: &Config) -> bool {
        cfg.media.open_on_hover && action == OPEN
    }

    fn menu(&self, cfg: &Config) -> Vec<MenuEntry> {
        vec![
            MenuEntry::new("", "Tampilkan cover album", 0, cfg.media.cover),
            MenuEntry::new("", "Tampilkan progres lagu", 1, cfg.media.progress),
            MenuEntry::new("", "Latar kartu", 2, cfg.media.card),
            MenuEntry::new("", "Buka detail saat mouse diarahkan", 3, cfg.media.open_on_hover),
            MenuEntry::new("", "Lirik berjalan", 4, cfg.media.lyrics),
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        let media = &mut cfg.media;
        let option = match id {
            0 => &mut media.cover,
            1 => &mut media.progress,
            2 => &mut media.card,
            4 => &mut media.lyrics,
            _ => &mut media.open_on_hover,
        };
        *option = !*option;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn track(playing: bool, at: u64) -> Track {
        Track {
            title: "Lagu".into(),
            artist: "Penyanyi".into(),
            album: String::new(),
            playing,
            paused: None,
            cover: None,
            clock: Some(Clock { position: Duration::from_secs(at), length: Duration::from_secs(200), read_at: Instant::now() }),
            shuffle: Some(false),
            repeat: Some(Repeat::None),
            seekable: true,
            previous: false,
            toggle: true,
            next: true,
            app: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify".into(),
            sources: 1,
            trouble: None,
            lyrics: None,
        }
    }

    /// Perintah yang hasilnya belum terlihat, dikirim saat `before` masih tampil.
    fn sent(command: u32, before: Track) -> Pending {
        let mut wanted = before.clone();
        wanted.expect(command);
        Pending { command, before, wanted, until: Instant::now(), insisted: false }
    }

    #[test]
    fn buttons_answer_before_the_player_does() {
        let old = track(true, 66);
        let waiting = sent(TOGGLE, old.clone());
        // Selama pemutarnya belum menuruti, yang tampil sudah jeda, di tempat yang sama.
        let mut shown = old.clone();
        waiting.preview(&mut shown);
        assert!(!shown.playing && shown.position().unwrap().as_secs() == 66 && !waiting.obeyed(&old));
        assert!(waiting.obeyed(&track(false, 66)));
        // Ditekan lagi sebelum sempat menuruti: kembali ke semula.
        let mut twice = waiting.wanted.clone();
        twice.expect(TOGGLE);
        assert!(twice.playing);
        let mut shown = old.clone();
        sent(SEEK + 100, old.clone()).preview(&mut shown);
        assert_eq!(shown.position().unwrap().as_secs(), 100);
        shown.expect(SHUFFLE);
        shown.expect(REPEAT);
        assert_eq!((shown.shuffle, shown.repeat), (Some(true), Some(Repeat::List)));
        let mut locked = Track { toggle: false, ..old };
        locked.expect(TOGGLE);
        assert!(locked.playing);
    }

    #[test]
    fn lyrics_are_asked_once_per_song_and_never_for_browsers() {
        let now = Instant::now();
        let mut singer = Singer::default();
        let song = track(true, 1);
        assert!(singer.follow(&song, now).is_none() && singer.ask_at.is_none());
        singer.on = true;
        singer.follow(&song, now);
        assert!(singer.request(&song, now).is_none());
        singer.follow(&song, now + Duration::from_secs(1));
        let asked = singer.request(&song, now + SETTLE).unwrap();
        assert_eq!((asked.title.as_str(), asked.seconds), ("Lagu", Some(200)));
        assert!(singer.request(&song, now + Duration::from_secs(99)).is_none());
        singer.answer(asked, Ok(Some(Arc::new(Lyrics::example()))), now);
        assert!(singer.follow(&song, now).is_some());
        let video = Track { app: "Chrome".into(), title: "Video".into(), ..song };
        assert!(singer.follow(&video, now).is_none() && singer.ask_at.is_none());
        singer.browsers = true;
        singer.follow(&video, now);
        assert!(singer.ask_at.is_some());
    }

    #[test]
    fn the_sung_line_replaces_the_title() {
        let cfg = Config::default();
        let line = |t: Track| match &show(t, &cfg, Detail::Full)[1] {
            Element::Lyric { line, below, .. } => (line.clone(), below.clone()),
            other => panic!("{other:?}"),
        };
        let text = "Baris yang sedang dinyanyikan";
        assert_eq!(line(example_with_lyrics()), (text.into(), "Judul lagu · Penyanyi".into()));
        let mut cfg = Config::default();
        Media::default().set_style("lirik", &mut cfg);
        assert!(cfg.media.lyrics);
        let views = [example_with_lyrics(), example()].map(|t| show(t, &cfg, Detail::Full));
        assert!(matches!(&views[0][0], Element::Lyric { line, below, .. } if line == text && below == "Baris berikutnya"));
        assert!(matches!(&views[1][0], Element::Text { title, .. } if title == "Judul lagu"));
    }

    #[test]
    fn a_player_that_ignores_buttons_is_noticed() {
        let pending = |command| sent(command, track(false, 66));
        let same = track(false, 66);
        for command in [TOGGLE, NEXT, PREVIOUS, SHUFFLE, REPEAT, SEEK + 10] {
            assert!(!pending(command).obeyed(&same), "{command}");
        }
        assert!(pending(TOGGLE).obeyed(&track(true, 66)));
        assert!(pending(PREVIOUS).obeyed(&track(false, 0)));
        assert!(pending(NEXT).obeyed(&Track { title: "Lain".into(), ..track(false, 66) }));
        assert!(pending(SHUFFLE).obeyed(&Track { shuffle: Some(true), ..same.clone() }));
        // Pemutar yang tidak melaporkan posisi tidak dituduh macet.
        assert!(pending(NEXT).obeyed(&Track { clock: None, ..same }));
    }

    #[test]
    fn players_have_readable_names() {
        let names = ["Spotify.exe", "MSEdge", "Contoso.Tune_8wekyb3d8bbwe!App", "foo.exe"].map(app_name);
        assert_eq!(names, ["Spotify", "Microsoft Edge", "Tune", "foo"]);
        assert!(opener("a.b_c!App").is_some() && opener("foo.exe").is_none());
    }

    #[test]
    fn unavailable_buttons_do_nothing() {
        let media = Media { track: Arc::new(Mutex::new(Some(track(false, 66)))), worker: None, lyrics: (false, false) };
        let view = media.view(&Config::default(), Detail::Full);
        assert_eq!(view.iter().skip(2).map(Element::action).collect::<Vec<_>>(), [NOTHING, TOGGLE, NEXT]);
    }

    #[test]
    fn progress_moves_only_while_playing() {
        let start = Instant::now();
        let clock = Clock { position: Duration::from_secs(50), length: Duration::from_secs(200), read_at: start };
        let later = start + Duration::from_secs(50);
        assert_eq!(clock.progress(false, later), 0.25);
        assert_eq!(clock.progress(true, later), 0.5);
        assert_eq!(clock.progress(true, start + Duration::from_secs(900)), 1.0);
    }
}
