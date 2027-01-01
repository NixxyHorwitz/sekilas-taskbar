//! Langit bergerak di belakang kepala pop-up cuaca.

use crate::canvas::{Area, Canvas};
use crate::modules::Sky;
use crate::sky::{back, capsule, cloud};
use std::f32::consts::{PI, TAU};

/// Ukuran di sini dalam piksel pada skala 100%, dihitung dari pojok kiri atas.
pub struct Scene {
    pub sky: Sky,
    pub night: bool,
    /// Kecepatan angin dalam km/jam.
    pub wind: f32,
    /// Detik sejak animasinya mulai.
    pub time: f32,
    /// Letak ikon matahari, sumber cahayanya.
    pub sun: (f32, f32),
}

/// Angka acak yang selalu sama untuk `k` yang sama, 0.0 sampai 1.0.
fn dice(k: u32) -> f32 {
    let mut h = k.wrapping_mul(0x9E37_79B9) ^ 0x5BD1_E995;
    h = (h ^ h >> 15).wrapping_mul(0x85EB_CA6B);
    h = (h ^ h >> 13).wrapping_mul(0xC2B2_AE35);
    (h ^ h >> 16) as f32 / u32::MAX as f32
}

fn alpha(color: u32, share: f32) -> u32 {
    let full = (color >> 24) as f32;
    ((full * share.clamp(0.0, 1.0)).round() as u32) << 24 | color & 0x00FF_FFFF
}

/// Terang kilat, 0.0 sampai 1.0: dua kedipan berdekatan lalu padam.
fn flash(since: f32) -> f32 {
    let second = if since > 0.22 { 0.8 * (-(since - 0.22) * 6.0).exp() } else { 0.0 };
    (-since * 10.0).exp().max(second)
}

const STORM_PERIOD: f32 = 5.2;

struct Stage<'a> {
    canvas: &'a mut Canvas,
    a: Area,
    u: f32,
    w: f32,
    h: f32,
}

impl Stage<'_> {
    fn shape(&mut self, (x, y, w, h): (f32, f32, f32, f32), color: u32, distance: impl Fn((f32, f32)) -> f32) {
        let (a, u) = (self.a, self.u);
        let area = Area::new(a.x + (x - 1.0) * u, a.y + (y - 1.0) * u, (w + 2.0) * u, (h + 2.0) * u);
        self.canvas.shape(area, (color, color), (0.0, 1.0), |px, py| distance(((px - a.x) / u, (py - a.y) / u)) * u);
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), r: f32, color: u32) {
        let (left, top) = (from.0.min(to.0) - r, from.1.min(to.1) - r);
        let (right, bottom) = (from.0.max(to.0) + r, from.1.max(to.1) + r);
        self.shape((left, top, right - left, bottom - top), color, |p| capsule(p, from, to, r));
    }

    fn dot(&mut self, (x, y): (f32, f32), r: f32, color: u32) {
        let u = self.u;
        self.canvas.fill(Area::circle(self.a.x + x * u, self.a.y + y * u, r * u), r * u, color);
    }

    /// Kabut lembut tanpa tepi yang jelas.
    fn haze(&mut self, (x, y, w, h): (f32, f32, f32, f32), blur: f32, color: u32) {
        let (a, u) = (self.a, self.u);
        self.canvas.shadow(Area::new(a.x + x * u, a.y + y * u, w * u, h * u), h * u / 2.0, blur * u, color);
    }

    fn stars(&mut self, time: f32) {
        for k in 0..18 {
            let at = (dice(k) * self.w, dice(k + 100) * self.h * 0.72);
            let beat = 0.5 + 0.5 * (time * (0.7 + 1.6 * dice(k + 200)) + TAU * dice(k + 300)).sin();
            self.dot(at, 0.5 + 0.7 * dice(k + 400), alpha(0xFFFF_F3C4, 0.25 + 0.7 * beat));
        }
    }

    fn clouds(&mut self, count: u32, strength: u32, speed: f32, time: f32) {
        for k in 0..count {
            let size = 2.0 + 1.9 * dice(k + 500);
            let (w, h) = (20.0 * size, 12.5 * size);
            let span = self.w + w;
            // Yang kecil terlihat lebih jauh, jadi bergerak lebih pelan.
            let x = (dice(k + 510) * 0.3 * span + k as f32 * span / count as f32 + time * speed * size / 3.0).rem_euclid(span) - w;
            let y = -0.35 * h + dice(k + 520) * (self.h * 0.55);
            self.shape((x, y, w, h), strength << 24 | 0xFE_FEFF, |p| cloud(((p.0 - x) / size, (p.1 - y) / size)) * size);
        }
    }

    fn rain(&mut self, count: u32, length: f32, slant: f32, time: f32) {
        let reach = self.h + 2.0 * length;
        for k in 0..count {
            let speed = 130.0 + 90.0 * dice(k + 600);
            let run = time * speed / reach + dice(k + 610);
            let (round, part) = (run as u32, run.fract());
            let x = dice(k * 131 + round % 977) * (self.w + slant * reach);
            let y = part * reach - length;
            let long = length * (0.7 + 0.6 * dice(k + 620));
            let top = (x - slant * y, y - long);
            self.line((top.0 + slant * long, top.1), (top.0, y), 0.45 + 0.3 * dice(k + 630), 0x86BF_E2FF);
        }
        // Percikan di dasar.
        for k in 0..count / 3 {
            let run = time * (1.6 + dice(k + 640)) + dice(k + 650);
            let (round, part) = (run as u32, run.fract());
            let (x, half) = (dice(k * 37 + round % 977 + 7000) * self.w, 0.6 + 3.4 * part);
            self.line((x - half, self.h - 1.6), (x + half, self.h - 1.6), 0.5, alpha(0xA0BF_E2FF, 1.0 - part));
        }
    }

    fn snow(&mut self, wind: f32, time: f32) {
        let reach = self.h + 8.0;
        for k in 0..34 {
            let size = 0.8 + 1.3 * dice(k + 700);
            let run = time * (9.0 + 9.0 * size) / reach + dice(k + 710);
            let (round, part) = (run as u32, run.fract());
            let sway = 4.0 * (time * (0.6 + dice(k + 720)) + TAU * dice(k + 730)).sin();
            let x = dice(k * 131 + round % 977 + 9000) * (self.w + 20.0) + sway + wind * 0.5 * part - 10.0;
            self.dot((x, part * reach - 4.0), size, 0xD0FD_FEFF);
        }
    }

    fn fog(&mut self, time: f32) {
        for k in 0..4 {
            let wide = self.w * (0.3 + 0.25 * dice(k + 800));
            let slide = (time * (0.16 + 0.08 * dice(k + 810)) + TAU * dice(k + 820)).sin();
            let x = (self.w - wide) / 2.0 + slide * self.w * 0.3;
            self.haze((x, 10.0 + k as f32 * self.h * 0.24, wide, 1.0), 30.0, 0x46FE_FEFF);
        }
    }

    /// Embusan angin: garis tipis bergelombang yang melintas lalu hilang.
    fn breeze(&mut self, count: u32, wind: f32, time: f32) {
        let pace = 1.0 / (5.5 - 3.0 * (wind / 40.0).min(1.0));
        for k in 0..count {
            let run = time * pace * (0.8 + 0.4 * dice(k + 900)) + dice(k + 910);
            let (round, part) = (run as u32, run.fract());
            let pick = |salt: u32| dice(k * 53 + round % 977 + salt);
            let (long, y) = (50.0 + 50.0 * pick(20_000), 10.0 + pick(21_000) * (self.h - 42.0));
            let centre = part * (self.w + long) - long / 2.0;
            let (bend, phase) = (1.6 + 2.0 * pick(22_000), TAU * pick(23_000));
            let color = alpha(0x90FF_FFFE, (part * PI).sin());
            self.shape((centre - long / 2.0, y - bend - 1.0, long, 2.0 * bend + 2.0), color, |p| {
                let along = (p.0 - centre) / (long / 2.0);
                let path = y + bend * (p.0 * 0.07 + phase).sin();
                // Meruncing di kedua ujungnya.
                (p.1 - path).abs() - 0.85 * (1.0 - along * along).max(0.0) + if along.abs() > 1.0 { 9.0 } else { 0.0 }
            });
        }
    }

    fn lightning(&mut self, radius: f32, time: f32) {
        let (round, since) = ((time / STORM_PERIOD) as u32, time % STORM_PERIOD);
        let light = flash(since);
        if light < 0.02 {
            return;
        }
        self.canvas.fill(self.a, radius, alpha(0x78FF_FFFE, light));
        let mut from = (self.w * (0.42 + 0.45 * dice(round + 3000)), -2.0);
        for k in 0..5 {
            let to = (from.0 + 18.0 * (dice(round * 7 + k + 3100) - 0.55), from.1 + self.h * 0.16);
            self.line(from, to, 1.0 - 0.12 * k as f32, alpha(0xFFFF_F3B0, light * 1.3));
            from = to;
        }
    }
}

/// Menggambar langitnya memenuhi kartu `a`. `u` adalah besar satu piksel skala 100%.
pub fn paint(canvas: &mut Canvas, a: Area, radius: f32, u: f32, scene: &Scene) {
    let &Scene { sky, night, wind, time, sun } = scene;
    canvas.gradient(a, radius, back(sky, night), (a.y, a.y + a.h));
    canvas.set_mask(Some((a, radius)));
    let mut stage = Stage { a, u, w: a.w / u, h: a.h / u, canvas };
    let open = matches!(sky, Sky::Clear | Sky::PartlyCloudy);
    if open && night {
        stage.stars(time);
        stage.haze((sun.0 - 10.0, sun.1 - 10.0, 20.0, 20.0), 34.0, 0x38FF_F3C4);
    } else if open {
        stage.haze((sun.0 - 14.0, sun.1 - 14.0, 28.0, 28.0), 54.0 + 5.0 * (time * 0.9).sin(), 0x70FF_E9A8);
    }
    let drift = 2.5 + wind * 0.3;
    match sky {
        Sky::Clear => stage.clouds(1, 0x1C, drift, time),
        Sky::PartlyCloudy => stage.clouds(3, 0x2E, drift, time),
        Sky::Cloudy | Sky::Unknown => stage.clouds(5, 0x26, drift, time),
        Sky::Fog => stage.fog(time),
        Sky::Snow => stage.clouds(3, 0x20, drift, time),
        Sky::Drizzle | Sky::Rain | Sky::Storm => stage.clouds(4, 0x18, drift, time),
    }
    let slant = (0.1 + wind * 0.014).min(0.6);
    match sky {
        Sky::Storm => stage.lightning(radius, time),
        Sky::Snow => stage.snow(wind, time),
        _ => {}
    }
    match sky {
        Sky::Drizzle => stage.rain(18, 5.0, slant, time),
        Sky::Rain => stage.rain(38, 9.0, slant, time),
        Sky::Storm => stage.rain(46, 10.0, slant + 0.08, time),
        _ => {}
    }
    let dry = open || matches!(sky, Sky::Cloudy | Sky::Unknown);
    let gusts = match wind {
        w if w >= 25.0 => 6,
        w if w >= 12.0 => 4,
        _ if dry => 2,
        _ => 0,
    };
    stage.breeze(gusts, wind, time);
    canvas.set_mask(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_stays_inside_the_card() {
        let (w, h) = (300, 110);
        let mut canvas = Canvas::new(w, h).unwrap();
        let card = Area::new(10.0, 10.0, 280.0, 90.0);
        for sky in crate::sky::ALL {
            for time in [0.0, 0.05, 1.7, 52.0, 3599.0] {
                canvas.reset(w, h).unwrap();
                paint(&mut canvas, card, 10.0, 1.0, &Scene { sky, night: time > 1.0, wind: 30.0, time, sun: (30.0, 30.0) });
                let pixels = canvas.pixels();
                let at = |x: i32, y: i32| pixels[(y * w + x) as usize];
                let outside = (0..w * h).filter(|k| !(10..290).contains(&(k % w)) || !(10..100).contains(&(k / w)));
                assert!(outside.into_iter().all(|k| pixels[k as usize] == 0), "{sky:?} {time}");
                assert_eq!((at(10, 10), at(289, 99), at(150, 50) >> 24), (0, 0, 255), "{sky:?} {time}");
            }
        }
    }

    #[test]
    fn lightning_fades_before_the_next_one() {
        assert!(flash(0.0) > 0.9 && flash(0.23) > 0.6 && flash(STORM_PERIOD - 1.0) < 0.02);
        assert!((0..999).all(|k| (0.0..=1.0).contains(&dice(k))));
    }
}
