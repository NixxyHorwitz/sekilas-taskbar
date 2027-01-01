//! Detail lagu yang sedang diputar, lengkap dengan kontrolnya.

use super::{Painter, Panel, Response, ease};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::lyrics::Lyrics;
use crate::modules::media::{
    Clock, Message, NEXT, PLAYER, PREVIOUS, REPEAT, SEEK, SEEK_STEPS, SHUFFLE, SOURCE, Shared, TOGGLE, Track, command,
};
use crate::platform;
use crate::render::{Face, Theme};
use crate::touch::Feel;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Media::MediaPlaybackAutoRepeatMode as Repeat;
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 300.0;
const PAD: f32 = 10.0;
const COVER: f32 = 80.0;
const HEIGHT: f32 = COVER + 2.0 * PAD;
/// Letak titik tengah tombol dan baris progres dari tepi atas sampul.
const CONTROLS: f32 = 50.0;
const PROGRESS: f32 = 73.0;
/// Baris keterangan saat pemutarnya bermasalah.
const NOTE: f32 = 30.0;
/// Lirik tampil di atas kontrolnya, supaya tombolnya tidak bergeser saat liriknya datang.
const LYRICS: f32 = 158.0;
const LINE_GAP: f32 = 9.0;
/// Klik di baris lirik nomor `aksi - LINE`.
const LINE: u32 = 20_000;
/// Lama pergeseran ke baris berikutnya.
const GLIDE: Duration = Duration::from_millis(380);
/// Setelah digulir sendiri, liriknya kembali mengikuti lagu sesudah selama ini.
const LOOK_AROUND: Duration = Duration::from_secs(4);

pub struct MediaPanel {
    track: Shared,
    worker: Sender<Message>,
    /// Yang terakhir digambar, supaya hanya digambar ulang kalau ada yang berubah.
    drawn: Option<(Option<Track>, u64, Option<usize>)>,
    sheet: Sheet,
}

/// Gulungan lirik. Semua ukuran dalam piksel layar.
#[derive(Default)]
struct Sheet {
    lyrics: Option<Arc<Lyrics>>,
    /// Tinggi tiap baris, dihitung sekali per lagu.
    heights: Vec<f32>,
    dpi: f32,
    /// Jarak gulir yang dituju, yang ditinggalkan, dan kapan mulai bergeser.
    target: f32,
    from: f32,
    started: Option<Instant>,
    /// Kapan terakhir digulir sendiri oleh pengguna.
    held: Option<Instant>,
}

impl Sheet {
    fn offset(&self) -> f32 {
        self.started.map_or(self.target, |start| self.from + (self.target - self.from) * ease(start, GLIDE))
    }

    fn gliding(&self) -> bool {
        self.started.is_some_and(|start| start.elapsed() < GLIDE)
    }

    fn looking(&self) -> bool {
        self.held.is_some_and(|at| at.elapsed() < LOOK_AROUND)
    }

    fn total(&self) -> f32 {
        self.heights.iter().sum()
    }

    /// Menyiapkan lirik lagu ini, dan bergeser ke baris yang sedang dinyanyikan.
    fn follow(&mut self, theme: &Theme, lyrics: &Arc<Lyrics>, line: Option<usize>, room: (f32, f32)) {
        let fresh = self.lyrics.as_ref().is_none_or(|old| !Arc::ptr_eq(old, lyrics)) || self.dpi != theme.px(1.0);
        if fresh {
            let height = |text: &str| theme.paragraph_height(Face::Strong, LYRIC, text, room.0) + theme.px(LINE_GAP);
            let heights = lyrics.0.iter().map(|l| height(if l.text.is_empty() { PAUSE } else { &l.text }).ceil()).collect();
            *self = Self { lyrics: Some(lyrics.clone()), heights, dpi: theme.px(1.0), ..Self::default() };
        }
        if self.looking() {
            return;
        }
        self.held = None;
        // Barisnya sedikit di atas tengah, jadi yang akan datang lebih banyak terlihat.
        let at = line.unwrap_or(0);
        let target = self.heights[..at].iter().sum::<f32>() + self.heights[at] / 2.0 - room.1 * 0.42;
        if (target - self.target).abs() > 0.5 {
            self.from = self.offset();
            self.target = target;
            self.started = (!fresh && platform::animations()).then(Instant::now);
        }
    }

    fn scroll(&mut self, pixels: f32) {
        if self.lyrics.is_some() {
            let last = self.total() - self.heights.last().copied().unwrap_or(0.0);
            self.target = (self.offset() + pixels).clamp(0.0, last.max(0.0));
            (self.started, self.held) = (None, Some(Instant::now()));
        }
    }
}

const LYRIC: f32 = 14.0;
/// Penanda bagian tanpa nyanyian.
const PAUSE: &str = "♪";

fn clock_text(time: Duration) -> String {
    let secs = time.as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn second(track: Option<&Track>) -> u64 {
    track.and_then(|t| t.clock.map(|c| c.position(t.playing, Instant::now()).as_secs())).unwrap_or(0)
}

fn sung(track: Option<&Track>) -> Option<usize> {
    track.and_then(|t| t.lyrics.as_ref()?.index(t.position()?))
}

impl MediaPanel {
    pub fn new(track: Shared, worker: Sender<Message>) -> Self {
        Self { track, worker, drawn: None, sheet: Sheet::default() }
    }

    fn paint_lyrics(&mut self, p: &mut Painter, a: Area, track: &Track, lyrics: &Arc<Lyrics>) {
        let theme = p.theme;
        let line = track.position().and_then(|at| lyrics.index(at));
        let width = a.w - p.px(2.0 * (PAD + 6.0));
        self.sheet.follow(theme, lyrics, line, (width, a.h));
        p.clip(Some(a));
        let mut y = a.y - self.sheet.offset();
        for (k, (words, &height)) in lyrics.0.iter().zip(&self.sheet.heights).enumerate() {
            let row = Area::new(a.x + p.px(PAD), y, a.w - p.px(2.0 * PAD), height);
            y += height;
            if row.y + row.h < a.y || row.y > a.y + a.h {
                continue;
            }
            let pointed = track.seekable && p.hit(row, LINE + k as u32);
            if pointed {
                p.canvas.fill(row, p.px(6.0), theme.ink(0x10));
            }
            // Makin dekat ke tepi makin pudar, jadi barisnya tidak terlihat terpotong.
            let middle = row.y + row.h / 2.0;
            let edge = ((middle - a.y).min(a.y + a.h - middle) / p.px(30.0)).clamp(0.0, 1.0);
            let ink = if Some(k) == line { 255.0 } else if pointed { 210.0 } else { 120.0 };
            let text = if words.text.is_empty() { PAUSE } else { &words.text };
            let place = Area::new(row.x + p.px(6.0), row.y + p.px(LINE_GAP / 2.0), width, height);
            p.canvas.paragraph(theme.font(Face::Strong, LYRIC), text, place, theme.ink((ink * edge) as u32));
        }
        p.clip(None);
        p.canvas.fill(Area::new(a.x + p.px(PAD), a.y + a.h, a.w - p.px(2.0 * PAD), 1.0), 0.0, theme.ink(0x18));
    }

    fn paint_track(&mut self, p: &mut Painter, whole: Area, track: &Track) {
        let theme = p.theme;
        if let Some(cover) = &track.cover {
            // Warna sampulnya merembes pelan ke latar.
            let tint = cover.tint();
            let inner = Area::new(whole.x + 1.0, whole.y + 1.0, whole.w - 2.0, whole.h - 2.0);
            p.canvas.gradient(inner, p.px(11.0), (0x7000_0000 | tint, tint), (whole.y, whole.y + whole.h * 0.8));
        }
        let mut frame = whole;
        if let Some(lyrics) = &track.lyrics {
            let above = Area { y: whole.y + p.px(6.0), h: p.px(LYRICS - 8.0), ..whole };
            self.paint_lyrics(p, above, track, lyrics);
            (frame.y, frame.h) = (whole.y + p.px(LYRICS).round(), whole.h - p.px(LYRICS).round());
        }
        let size = p.px(COVER).round();
        let square = Area::new((frame.x + p.px(PAD)).round(), (frame.y + p.px(PAD)).round(), size, size);
        let glow = Area { y: square.y + p.px(2.0), ..square };
        p.canvas.shadow(glow, p.px(7.0), p.px(7.0), 0x48000000);
        match &track.cover {
            Some(cover) => p.canvas.picture(square, p.px(7.0), &cover.large),
            None => {
                p.brand(square, p.px(7.0));
                p.icon('\u{EC4F}', 32.0, square, 0xFFFFFFFF);
            }
        }

        // Semua yang lain disusun di kanan sampul, setinggi sampulnya.
        let left = square.x + size + p.px(12.0);
        let column = Area::new(left, square.y, frame.x + frame.w - p.px(PAD) - left, size);
        let mut title = Area { y: column.y - p.px(1.0), h: p.px(18.0), ..column };
        if track.sources > 1 {
            // Pindah pemutar, misalnya dari Spotify ke browser.
            let side = p.px(20.0);
            title.w -= side + p.px(4.0);
            p.icon_button('\u{E8AB}', Area::new(column.x + column.w - side, title.y, side, side), SOURCE);
        }
        p.text((Face::Strong, 14.0), &track.title, title, theme.ink(0xFF), DT_LEFT);
        let album = !track.album.is_empty() && track.album != track.title;
        let credit = if album { format!("{} · {}", track.artist, track.album) } else { track.artist.clone() };
        let credit = if track.sources > 1 { format!("{} · {credit}", track.player()) } else { credit };
        let below = Area { y: title.y + title.h, h: p.px(16.0), ..column };
        p.text((Face::Text, 12.0), &credit, below, theme.ink(0xB8), DT_LEFT);

        if let Some(clock) = &track.clock {
            self.paint_progress(p, column, track, clock);
        }
        self.paint_controls(p, column, track);

        if let Some(complaint) = track.complaint() {
            let row = Area::new(square.x, square.y + size + p.px(6.0), frame.w - p.px(2.0 * PAD), p.px(NOTE - 6.0));
            p.canvas.fill(row, p.px(6.0), 0x30FFA23C);
            let warm = if theme.is_light() { 0xFF9A5300 } else { 0xFFFFC27A };
            let text = Area { x: row.x + p.px(9.0), w: row.w - p.px(18.0), ..row };
            p.text((Face::Text, 11.5), &complaint, text, warm, DT_LEFT);
            if track.can_open() {
                let button = Area { x: row.x + row.w - p.px(104.0), w: p.px(104.0), ..row };
                p.button(&format!("Buka {}", track.player()), button, theme.ink(0xFF), PLAYER);
            }
        } else if track.can_open() {
            p.hit(square, PLAYER);
        }
    }

    fn paint_progress(&self, p: &mut Painter, column: Area, track: &Track, clock: &Clock) {
        let theme = p.theme;
        let now = Instant::now();
        // Waktunya di kedua ujung garis. Rekaman yang lebih dari sejam butuh tempat lebih lebar.
        let side = p.px(if clock.length.as_secs() >= 3600 { 46.0 } else { 32.0 });
        let row = Area { y: column.y + p.px(PROGRESS - 8.0), h: p.px(16.0), ..column };
        let line = Area::new(row.x + side, row.y + p.px(6.0), row.w - 2.0 * side, p.px(4.0));
        let mut wanted = None;
        if track.seekable {
            // Garisnya dibagi menjadi bagian-bagian kecil yang masing-masing bisa diklik.
            let step = line.w / SEEK_STEPS as f32;
            for k in 0..SEEK_STEPS {
                let part = Area::new(line.x + step * k as f32, line.y - p.px(5.0), step, p.px(14.0));
                if p.hit(part, SEEK + k) {
                    wanted = Some(k as f32 / SEEK_STEPS as f32);
                }
            }
        }
        let share = clock.progress(track.playing, now);
        let bar = if wanted.is_some() { Area { y: line.y - p.px(1.0), h: p.px(6.0), ..line } } else { line };
        p.canvas.fill(bar, bar.h, theme.ink(0x2C));
        p.canvas.fill(Area { w: (bar.w * share).max(bar.h), ..bar }, bar.h, p.accent());
        if let Some(wanted) = wanted {
            let knob = Area::circle(bar.x + bar.w * wanted, bar.y + bar.h / 2.0, p.px(5.0));
            p.canvas.fill(knob, p.px(5.0), theme.ink(0xFF));
        }
        let shown = wanted.map_or(clock.position(track.playing, now), |w| clock.length.mul_f32(w));
        p.text((Face::Text, 11.0), &clock_text(shown), row, theme.ink(0xA0), DT_LEFT);
        p.text((Face::Text, 11.0), &clock_text(clock.length), row, theme.ink(0xA0), DT_RIGHT);
    }

    fn paint_controls(&self, p: &mut Painter, column: Area, track: &Track) {
        let theme = p.theme;
        let middle = (column.x + column.w / 2.0, column.y + p.px(CONTROLS));
        let button = Area::circle(middle.0, middle.1, p.px(14.0));
        let feel = if track.toggle { p.key(button, TOGGLE) } else { Feel::default() };
        // Tombol utamanya membesar, dikelilingi cincin cahaya tipis.
        let radius = p.px(14.0 + 1.5 * feel.glow) * feel.scale();
        let halo = radius + p.px(4.0) * feel.glow;
        p.canvas.fill(Area::circle(middle.0, middle.1, halo), halo, theme.ink(feel.back()));
        let disc = Area::circle(middle.0, middle.1, radius);
        p.canvas.fill(disc, radius, theme.ink(if track.toggle { feel.alpha(0xE0) } else { 0x60 }));
        let (glyph, ink) = (if track.playing { '\u{E769}' } else { '\u{E768}' }, if theme.is_light() { 0xFFFFFFFF } else { 0xFF1A1B20 });
        p.icon(glyph, feel.icon(12.0), button, ink);

        let repeat = track.repeat.map(|mode| (if mode == Repeat::Track { '\u{E8ED}' } else { '\u{E8EE}' }, mode != Repeat::None));
        let buttons = [
            (-68.0, SHUFFLE, 12.0, track.shuffle.is_some(), ('\u{E8B1}', track.shuffle == Some(true))),
            (-36.0, PREVIOUS, 13.0, track.previous, ('\u{E892}', false)),
            (36.0, NEXT, 13.0, track.next, ('\u{E893}', false)),
            (68.0, REPEAT, 12.0, repeat.is_some(), repeat.unwrap_or(('\u{E8EE}', false))),
        ];
        for (dx, action, size, available, (glyph, on)) in buttons {
            let a = Area::circle(middle.0 + p.px(dx), middle.1, p.px(14.0));
            if !available {
                p.icon(glyph, size, a, theme.ink(0x40));
                continue;
            }
            let feel = p.key(a, action);
            p.key_back(a, a.w, feel);
            let ink = if on { p.accent() } else { theme.ink(feel.alpha(0xC0)) };
            p.icon(glyph, feel.icon(size), a, ink);
            if on {
                p.canvas.fill(Area::circle(a.x + a.w / 2.0, a.y + a.h - p.px(2.5), p.px(1.25)), p.px(1.25), ink);
            }
        }
    }
}

impl Panel for MediaPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height = match &*self.track.lock().unwrap() {
            Some(track) => {
                let extra = |on, height| if on { height } else { 0.0 };
                HEIGHT + extra(track.trouble.is_some(), NOTE) + extra(track.lyrics.is_some(), LYRICS)
            }
            None => 56.0,
        };
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let track = self.track.lock().unwrap().clone();
        match &track {
            Some(track) => self.paint_track(p, frame, track),
            None => p.text((Face::Text, 13.0), "Tidak ada lagu yang diputar", frame, p.theme.ink(0xB0), DT_CENTER),
        }
        let (at, line) = (second(track.as_ref()), sung(track.as_ref()));
        self.drawn = Some((track, at, line));
    }

    fn click(&mut self, action: u32) -> Response {
        if action == PLAYER {
            if let Some(track) = &*self.track.lock().unwrap() {
                track.open();
            }
            return Response::Close;
        }
        let message = match action.checked_sub(LINE) {
            Some(line) => {
                let track = self.track.lock().unwrap();
                let lyrics = track.as_ref().and_then(|t| t.lyrics.as_ref());
                let Some(line) = lyrics.and_then(|l| l.0.get(line as usize)) else { return Response::Stay };
                self.sheet.held = None;
                Message::Jump(line.at)
            }
            None => Message::Command(action),
        };
        command(&self.track, &self.worker, message);
        Response::Stay
    }

    fn scroll(&mut self, pixels: f32) {
        self.sheet.scroll(pixels);
    }

    fn moving(&self) -> bool {
        self.sheet.gliding()
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let track = self.track.lock().unwrap();
        let (at, line) = (second(track.as_ref()), sung(track.as_ref()));
        let returning = self.sheet.held.is_some() && !self.sheet.looking();
        returning || self.drawn.as_ref().is_none_or(|(old, was, before)| *old != *track || *was != at || *before != line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tombol putar dari biasa, ditunjuk, ditekan, sampai memantul: `cargo test feel_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn feel_sheet() {
        use crate::canvas::Canvas;
        use crate::modules::media::{example, show};
        use crate::modules::{Detail, Element};
        use crate::touch::Touched;
        let (w, h) = (300, 150);
        let states = [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (1.0, 0.5), (1.0, 1.0), (1.0, -0.2)];
        for (light, name) in [(false, "gelap"), (true, "terang")] {
            let theme = Theme::new(120, light);
            let mut text = format!("P3\n{} {}\n255\n", w * 2, h * states.len() as i32);
            let back: u32 = if light { 0xEEEFF3 } else { 0x1C1D20 };
            for (glow, press) in states {
                let touched = Some(Touched { action: TOGGLE, feel: Feel { glow, press } });
                let mut canvas = Canvas::new(w, h).unwrap();
                theme.touch.set(touched);
                let row = Area::new(0.0, 0.0, w as f32, 60.0);
                theme.draw_row(&mut canvas, &show(example(), &Config::default(), Detail::Full), row, 1.0, None);
                let row = Area::new(0.0, 80.0, 40.0, 60.0);
                theme.draw_row(&mut canvas, &[Element::Icon { glyph: '\u{E896}', action: TOGGLE }], row, 1.0, None);
                let bar = canvas.pixels();
                let mut canvas = Canvas::new(w, h).unwrap();
                let mut p = Painter::new(&mut canvas, &theme, None);
                p.touched = touched;
                let (sender, _inbox) = std::sync::mpsc::channel();
                let panel = MediaPanel::new(Shared::default(), sender);
                panel.paint_controls(&mut p, Area::new(20.0, 10.0, 260.0, 100.0), &example());
                let popup = canvas.pixels();
                for y in 0..h as usize {
                    for p in [&bar, &popup].iter().flat_map(|all| &all[y * w as usize..(y + 1) * w as usize]) {
                        for s in [16, 8, 0] {
                            let value = (p >> s & 0xFF) + (back >> s & 0xFF) * (255 - (p >> 24)) / 255;
                            text += &format!("{} ", value.min(255));
                        }
                    }
                }
            }
            std::fs::write(std::env::temp_dir().join(format!("rasa-{name}.ppm")), text).unwrap();
        }
    }

    /// Pop-up lagu dengan lirik contoh, di tengah pergeseran dan sesudahnya.
    #[test]
    fn lyrics_scroll_with_the_song_and_jump_on_click() {
        use crate::modules::media::example_with_lyrics;
        use crate::popup::tests::render;
        let (sender, inbox) = std::sync::mpsc::channel();
        let line = |k: u64| crate::lyrics::Line { at: Duration::from_secs(k * 10), text: format!("Baris nomor {k} yang cukup panjang untuk dilipat jadi dua") };
        let lyrics = Lyrics((0..30).map(line).collect());
        let mut track = example_with_lyrics();
        (track.seekable, track.lyrics) = (true, Some(Arc::new(lyrics)));
        track.jump(Duration::from_secs(105));
        let shared: Shared = Arc::new(std::sync::Mutex::new(Some(track)));
        let mut panel = MediaPanel::new(shared.clone(), sender);
        let (hits, ..) = render(&mut panel, None);
        assert!(hits.iter().any(|h| h.1 == LINE + 10) && !hits.iter().any(|h| h.1 == LINE + 29));
        assert!(hits.iter().any(|h| h.1 == TOGGLE));
        // Lompat langsung terlihat, tanpa menunggu pemutarnya.
        panel.click(LINE + 12);
        assert_eq!(shared.lock().unwrap().as_ref().unwrap().position().unwrap().as_secs(), 120);
        assert!(matches!(inbox.try_recv(), Ok(Message::Jump(at)) if at.as_secs() == 120));
        panel.scroll(-99_999.0);
        assert!(panel.sheet.looking() && panel.sheet.offset() == 0.0);
        let (hits, ..) = render(&mut panel, None);
        assert!(hits.iter().any(|h| h.1 == LINE));
    }

    #[test]
    fn times_read_like_a_player() {
        let text = |secs| clock_text(Duration::from_secs(secs));
        assert_eq!([0, 65, 3725].map(text), ["0:00", "1:05", "1:02:05"]);
    }
}
