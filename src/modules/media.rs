//! Lagu yang sedang diputar beserta kontrolnya.
//!
//! Memakai sesi media milik Windows, jadi jalan dengan Spotify, YouTube di browser,
//! dan pemutar lain yang muncul di flyout volume. Windows memberi tahu setiap ada
//! perubahan, sehingga thread ini tidur selama lagunya tidak berganti.

use super::{Clicked, Detail, Element, MenuEntry, Module, Notice};
use crate::config::Config;
use crate::cover::{self, Cover};
use crate::platform;
use crate::popup::Panel;
use crate::popup::media::MediaPanel;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Com::IStream;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;
use windows::core::Result;

pub const TOGGLE: u32 = 0;
pub const PREVIOUS: u32 = 1;
pub const NEXT: u32 = 2;
/// Membuka pop-up detail lagu.
const OPEN: u32 = 3;
pub const SHUFFLE: u32 = 4;
pub const REPEAT: u32 = 5;
/// Perintah di atas ini berarti "lompat ke bagian lagu ke-(perintah - SEEK)".
pub const SEEK: u32 = 1000;
pub const SEEK_STEPS: u32 = 200;

/// Lagu yang dijeda selama ini cukup ditampilkan ringkas.
const REST_AFTER: Duration = Duration::from_secs(60);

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
        // Dibulatkan supaya widget tidak digambar ulang untuk gerakan di bawah satu piksel.
        (share.clamp(0.0, 1.0) * 200.0).round() / 200.0
    }
}

pub enum Message {
    Command(u32),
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
}

fn run(shared: &Mutex<Option<Track>>, sender: &Sender<Message>, inbox: &Receiver<Message>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let manager = loop {
        match connect(sender) {
            Ok(manager) => break manager,
            Err(_) => std::thread::sleep(Duration::from_secs(30)),
        }
    };
    let mut watched = Watched::current(&manager, sender);
    let (mut cover, mut cover_stale) = (None, true);
    loop {
        // Gagal berarti tidak ada pemutar aktif, jadi modul disembunyikan.
        let session = watched.as_ref().map(|w| &w.session);
        if std::mem::take(&mut cover_stale) {
            cover = session.and_then(|s| read_cover(s).ok()).map(Arc::new);
        }
        let mut track = session.and_then(|s| read(s, cover.clone()).ok()).filter(|t| !t.title.is_empty());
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

        let Ok(first) = inbox.recv() else { return };
        // Pergantian lagu mengirim beberapa kejadian sekaligus, jadi cukup dibaca sekali.
        std::thread::sleep(Duration::from_millis(60));
        for message in std::iter::once(first).chain(inbox.try_iter()) {
            match message {
                Message::Command(command) => {
                    if let Some(watched) = &watched {
                        let _ = send(&watched.session, command);
                    }
                }
                Message::SessionChanged => {
                    watched = Watched::current(&manager, sender);
                    cover_stale = true;
                }
                Message::TrackChanged => cover_stale = true,
                Message::PlaybackChanged => {}
            }
        }
    }
}

fn connect(sender: &Sender<Message>) -> Result<SessionManager> {
    let manager = SessionManager::RequestAsync()?.get()?;
    let sender = sender.clone();
    manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        let _ = sender.send(Message::SessionChanged);
        Ok(())
    }))?;
    Ok(manager)
}

/// Sesi yang sedang dipantau. Pendaftarannya dicabut saat pindah ke pemutar lain.
struct Watched {
    session: Session,
    tokens: Option<[EventRegistrationToken; 3]>,
}

impl Watched {
    fn current(manager: &SessionManager, sender: &Sender<Message>) -> Option<Self> {
        let session = manager.GetCurrentSession().ok()?;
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
        Some(Self { session, tokens })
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
    let picture = session.TryGetMediaPropertiesAsync()?.get()?.Thumbnail()?.OpenReadAsync()?.get()?;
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
    let info = session.TryGetMediaPropertiesAsync()?.get()?;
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
        cover,
        clock: read_clock(session).ok().flatten(),
    })
}

fn send(session: &Session, command: u32) -> Result<bool> {
    match command {
        PREVIOUS => session.TrySkipPreviousAsync()?.get(),
        NEXT => session.TrySkipNextAsync()?.get(),
        SHUFFLE => {
            let active = session.GetPlaybackInfo()?.IsShuffleActive().and_then(|v| v.Value()).unwrap_or(false);
            session.TryChangeShuffleActiveAsync(!active)?.get()
        }
        REPEAT => {
            let mode = session.GetPlaybackInfo()?.AutoRepeatMode().and_then(|v| v.Value()).unwrap_or(Repeat::None);
            let next = match mode {
                Repeat::None => Repeat::List,
                Repeat::List => Repeat::Track,
                _ => Repeat::None,
            };
            session.TryChangeAutoRepeatModeAsync(next)?.get()
        }
        SEEK.. => {
            let timeline = session.GetTimelineProperties()?;
            let (start, end) = (timeline.StartTime()?.Duration, timeline.EndTime()?.Duration);
            let target = start + (end - start) * i64::from(command - SEEK) / i64::from(SEEK_STEPS);
            session.TryChangePlaybackPositionAsync(target)?.get()
        }
        _ => session.TryTogglePlayPauseAsync()?.get(),
    }
}

impl Module for Media {
    fn id(&self) -> &'static str {
        "media"
    }

    fn name(&self) -> &'static str {
        "Lagu"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let Some(track) = self.track.lock().unwrap().clone() else { return Vec::new() };
        let media = &cfg.media;
        let mini = detail == Detail::Mini;
        let progress = track.clock.filter(|_| media.progress && !mini).map(|c| c.progress(track.playing, Instant::now()));
        let mut elements = vec![
            Element::Song {
                // Tampilan mini hanya cover, jadi tanpa cover yang tersisa adalah ikon musik.
                cover: if media.cover { Some(track.cover) } else { mini.then_some(None) },
                progress,
                card: media.card && !mini,
                playing: track.playing,
                action: OPEN,
            },
            Element::Text {
                title: track.title,
                subtitle: track.artist,
                max_width: media.max_width,
                action: OPEN,
            },
            Element::Button { glyph: '\u{E892}', action: PREVIOUS },
            Element::Button { glyph: if track.playing { '\u{E769}' } else { '\u{E768}' }, action: TOGGLE },
            Element::Button { glyph: '\u{E893}', action: NEXT },
        ];
        elements.truncate(match detail {
            Detail::Full => 5,
            Detail::Compact => 2,
            Detail::Mini => 1,
        });
        elements
    }

    fn resting(&self, _cfg: &Config) -> bool {
        let track = self.track.lock().unwrap();
        track.as_ref().and_then(|t| t.paused).is_some_and(|since| since.elapsed() > REST_AFTER)
    }

    fn headline(&self, _cfg: &Config) -> Option<String> {
        self.track.lock().unwrap().as_ref().filter(|t| t.playing).map(|t| t.title.clone())
    }

    fn tick(&mut self, cfg: &Config) -> Option<Notice> {
        if self.worker.is_none() && cfg.shows(self.id()) {
            let (sender, inbox) = channel();
            let (shared, own_sender) = (self.track.clone(), sender.clone());
            std::thread::spawn(move || run(&shared, &own_sender, &inbox));
            self.worker = Some(sender);
        }
        None
    }

    fn click(&mut self, action: u32, _cfg: &Config) -> Clicked {
        if action == OPEN {
            return Clicked::OpenPopup;
        }
        if let Some(worker) = &self.worker {
            let _ = worker.send(Message::Command(action));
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
        ]
    }

    fn menu_click(&mut self, id: u32, cfg: &mut Config) {
        let media = &mut cfg.media;
        let option = match id {
            0 => &mut media.cover,
            1 => &mut media.progress,
            2 => &mut media.card,
            _ => &mut media.open_on_hover,
        };
        *option = !*option;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
