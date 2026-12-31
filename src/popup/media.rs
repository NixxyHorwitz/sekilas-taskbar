//! Detail lagu yang sedang diputar, lengkap dengan kontrolnya.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::Module;
use crate::modules::media::{Clock, Message, NEXT, PREVIOUS, REPEAT, SEEK, SEEK_STEPS, SHUFFLE, Shared, TOGGLE, Track};
use crate::render::{Face, Theme};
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

pub struct MediaPanel {
    track: Shared,
    worker: Sender<Message>,
    /// Yang terakhir digambar, supaya hanya digambar ulang kalau ada yang berubah.
    drawn: Option<(Option<Track>, u64)>,
}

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

impl MediaPanel {
    pub fn new(track: Shared, worker: Sender<Message>) -> Self {
        Self { track, worker, drawn: None }
    }

    fn paint_track(&self, p: &mut Painter, frame: Area, track: &Track) {
        let theme = p.theme;
        if let Some(cover) = &track.cover {
            // Warna sampulnya merembes pelan ke latar.
            let tint = cover.tint();
            let inner = Area::new(frame.x + 1.0, frame.y + 1.0, frame.w - 2.0, frame.h - 2.0);
            p.canvas.gradient(inner, p.px(11.0), (0x7000_0000 | tint, tint), (frame.y, frame.y + frame.h * 0.8));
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
        let title = Area { y: column.y - p.px(1.0), h: p.px(18.0), ..column };
        p.text((Face::Strong, 14.0), &track.title, title, theme.ink(0xFF), DT_LEFT);
        let album = !track.album.is_empty() && track.album != track.title;
        let credit = if album { format!("{} · {}", track.artist, track.album) } else { track.artist.clone() };
        let below = Area { y: title.y + title.h, h: p.px(16.0), ..column };
        p.text((Face::Text, 12.0), &credit, below, theme.ink(0xB8), DT_LEFT);

        if let Some(clock) = &track.clock {
            self.paint_progress(p, column, track, clock);
        }
        self.paint_controls(p, column, track);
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
        let radius = p.px(14.0);
        let disc = Area::circle(middle.0, middle.1, radius);
        let hover = p.hit(disc, TOGGLE);
        p.canvas.fill(disc, radius, theme.ink(if hover { 0xFF } else { 0xE8 }));
        let (glyph, ink) = (if track.playing { '\u{E769}' } else { '\u{E768}' }, if theme.is_light() { 0xFFFFFFFF } else { 0xFF1A1B20 });
        p.icon(glyph, 12.0, disc, ink);

        let repeat = track.repeat.map(|mode| (if mode == Repeat::Track { '\u{E8ED}' } else { '\u{E8EE}' }, mode != Repeat::None));
        let buttons = [
            (-68.0, SHUFFLE, 12.0, track.shuffle.map(|on| ('\u{E8B1}', on))),
            (-36.0, PREVIOUS, 13.0, Some(('\u{E892}', false))),
            (36.0, NEXT, 13.0, Some(('\u{E893}', false))),
            (68.0, REPEAT, 12.0, repeat),
        ];
        for (dx, action, size, look) in buttons {
            let Some((glyph, on)) = look else { continue };
            let a = Area::circle(middle.0 + p.px(dx), middle.1, p.px(14.0));
            let hover = p.hit(a, action);
            if hover {
                p.canvas.fill(a, a.w, theme.ink(0x1C));
            }
            let ink = if on { p.accent() } else { theme.ink(if hover { 0xFF } else { 0xC8 }) };
            p.icon(glyph, size, a, ink);
            if on {
                p.canvas.fill(Area::circle(a.x + a.w / 2.0, a.y + a.h - p.px(2.5), p.px(1.25)), p.px(1.25), ink);
            }
        }
    }
}

impl Panel for MediaPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height = if self.track.lock().unwrap().is_some() { HEIGHT } else { 56.0 };
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let track = self.track.lock().unwrap().clone();
        match &track {
            Some(track) => self.paint_track(p, frame, track),
            None => p.text((Face::Text, 13.0), "Tidak ada lagu yang diputar", frame, p.theme.ink(0xB0), DT_CENTER),
        }
        let at = second(track.as_ref());
        self.drawn = Some((track, at));
    }

    fn click(&mut self, action: u32) -> Response {
        let _ = self.worker.send(Message::Command(action));
        Response::Stay
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        let track = self.track.lock().unwrap();
        let at = second(track.as_ref());
        self.drawn.as_ref().is_none_or(|(old, was)| *old != *track || *was != at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_like_a_player() {
        let text = |secs| clock_text(Duration::from_secs(secs));
        assert_eq!([0, 65, 3725].map(text), ["0:00", "1:05", "1:02:05"]);
    }
}
