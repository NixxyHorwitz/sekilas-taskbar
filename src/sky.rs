//! Ikon cuaca. Tiap bentuk dihitung dari jarak ke tepinya, jadi halus di ukuran berapa pun.

use crate::canvas::{Area, Canvas, length};
use crate::modules::Sky;

type Point = (f32, f32);
type Colors = (u32, u32);

const SUN: Colors = (0xFFFFE27A, 0xFFFF9F1C);
const MOON: Colors = (0xFFFFF3C4, 0xFFF2C65A);
const WHITE: Colors = (0xFFFEFEFF, 0xFFC3D4F2);
const GREY: Colors = (0xFFDCE4F2, 0xFF93A4C3);
const DARK: Colors = (0xFF9FAECB, 0xFF5D6C8E);
const BOLT: Colors = (0xFFFFEB70, 0xFFFFA51F);
const RAIN: Colors = (0xFF8AD0FF, 0xFF2F8BFF);
const SNOW: Colors = (0xFFFDFEFF, 0xFFD5E8FF);

/// Langit di belakang kepala pop-up, atas dan bawah: siang, lalu malam.
pub const BACKS: [Colors; 14] = [
    (0xFF1F5FC4, 0xFF4A90E2), (0xFF2A66BE, 0xFF5E97D8), (0xFF48607F, 0xFF728AA8), (0xFF596573, 0xFF808C99),
    (0xFF2F4A68, 0xFF587999), (0xFF23263C, 0xFF50567A), (0xFF4B6B95, 0xFF7E9DC2),
    (0xFF0A1231, 0xFF2A3A72), (0xFF111A3B, 0xFF33437A), (0xFF1B2538, 0xFF3A4A66), (0xFF262D38, 0xFF48525F),
    (0xFF131F33, 0xFF2F455F), (0xFF11121F, 0xFF34375A), (0xFF202F4D, 0xFF465F8A),
];

#[cfg(test)]
pub const ALL: [Sky; 9] = [
    Sky::Clear, Sky::PartlyCloudy, Sky::Cloudy, Sky::Fog, Sky::Drizzle, Sky::Rain, Sky::Snow, Sky::Storm, Sky::Unknown,
];

pub fn back(sky: Sky, night: bool) -> Colors {
    let index = match sky {
        Sky::Clear => 0,
        Sky::PartlyCloudy => 1,
        Sky::Cloudy | Sky::Unknown => 2,
        Sky::Fog => 3,
        Sky::Drizzle | Sky::Rain => 4,
        Sky::Storm => 5,
        Sky::Snow => 6,
    };
    BACKS[index + if night { 7 } else { 0 }]
}

pub fn circle((x, y): Point, (cx, cy): Point, r: f32) -> f32 {
    length(x - cx, y - cy) - r
}

/// Garis tebal dengan ujung bulat.
pub fn capsule((x, y): Point, a: Point, b: Point, r: f32) -> f32 {
    let (px, py, bx, by) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let along = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    length(px - bx * along, py - by * along) - r
}

/// Rumus Inigo Quilez; negatif di dalam segi banyak.
fn polygon((x, y): Point, corners: &[Point]) -> f32 {
    let (mut nearest, mut sign) = (f32::MAX, 1.0);
    let mut previous = corners[corners.len() - 1];
    for &corner in corners {
        nearest = nearest.min(capsule((x, y), corner, previous, 0.0));
        let edge = (previous.0 - corner.0, previous.1 - corner.1);
        let from = (x - corner.0, y - corner.1);
        let crossing = [y >= corner.1, y < previous.1, edge.0 * from.1 > edge.1 * from.0];
        if crossing.iter().all(|&c| c) || !crossing.iter().any(|&c| c) {
            sign = -sign;
        }
        previous = corner;
    }
    sign * nearest
}

/// Gabungan dengan lekukan yang membulat.
pub fn blend(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k / 4.0
}

/// Awan selebar 20 dan setinggi 12.5 dengan pojok kiri atas di (0, 0).
pub fn cloud(p: Point) -> f32 {
    let base = capsule(p, (3.7, 8.8), (16.3, 8.8), 3.7);
    let puffs = blend(circle(p, (7.0, 6.2), 4.3), circle(p, (12.4, 5.3), 5.3), 1.2);
    blend(base, puffs, 1.4)
}

/// Menggambar dalam kotak 28 x 28 yang diperbesar ke `a`. `time` adalah detik animasinya, atau
/// `None` untuk ikon yang diam.
pub fn draw(canvas: &mut Canvas, a: Area, sky: Sky, night: bool, time: Option<f32>) {
    let u = a.w / 28.0;
    let swing = |pace: f32, reach: f32| time.map_or(0.0, |t| (t * pace).sin() * reach);
    // `top` dan `bottom` membatasi gradasi, sekaligus area yang perlu dihitung.
    let mut fill = |colors: Colors, top: f32, bottom: f32, distance: &dyn Fn(Point) -> f32| {
        let area = Area::new(a.x, a.y + (top - 1.0) * u, a.w, (bottom - top + 2.0) * u);
        let span = (a.y + top * u, a.y + bottom * u);
        canvas.shape(area, colors, span, |x, y| distance(((x - a.x) / u, (y - a.y) / u)) * u);
    };
    let mut light = |centre: Point, r: f32| {
        let (cx, cy) = centre;
        if night {
            // Bulan sabit: lingkaran yang digigit lingkaran lain.
            let r = r * 1.15;
            let bite = (cx + r * 0.55, cy - r * 0.35);
            fill(MOON, cy - r, cy + r, &|p| circle(p, centre, r).max(-circle(p, bite, r * 0.86)));
            for (at, pace, size) in [((20.4, 7.0), 1.7, 1.0), ((24.3, 13.2), 2.3, 0.75)] {
                // Bintang yang berkelip, hanya di langit cerah.
                if time.is_some() && sky == Sky::Clear {
                    let size = size * (1.0 + swing(pace, 0.45));
                    fill(MOON, at.1 - 2.0, at.1 + 2.0, &|p| star(p, at, size));
                }
            }
            return;
        }
        let (turn, inner, outer) = (time.unwrap_or(0.0) * 0.35, r * 1.32, r * (1.58 + swing(1.6, 0.05)));
        fill(SUN, cy - outer, cy + outer, &|p| {
            let far = length(p.0 - cx, p.1 - cy);
            // Sudut mahal dihitung, dan hanya perlu di antara pangkal dan ujung sinarnya.
            if far < (r + inner) / 2.0 - r * 0.07 || far > outer + r * 0.13 + 1.0 {
                return if far < inner { far - r } else { far - outer - r * 0.13 };
            }
            // Delapan sinar, cukup hitung yang terdekat.
            let step = std::f32::consts::FRAC_PI_4;
            let angle = (((p.1 - cy).atan2(p.0 - cx) - turn) / step).round() * step + turn;
            let ray = |d: f32| (cx + angle.cos() * d, cy + angle.sin() * d);
            circle(p, centre, r).min(capsule(p, ray(inner), ray(outer), r * 0.13))
        });
    };
    match sky {
        Sky::Clear => return light((14.0, 14.0), 7.6),
        Sky::PartlyCloudy => light((10.5, 10.5), 5.6),
        _ => {}
    }
    let drift = swing(0.9, 0.9);
    // Yang jatuh digambar lebih dulu supaya muncul dari balik awannya.
    match (sky, time) {
        (Sky::Drizzle, None) => fill(RAIN, 18.0, 23.5, &|p| drops(p, &[10.5, 17.0], 18.8, 2.6)),
        (Sky::Rain, None) => fill(RAIN, 17.5, 25.5, &|p| drops(p, &[8.5, 14.0, 19.5], 18.2, 5.6)),
        (Sky::Storm, None) => fill(RAIN, 17.5, 24.0, &|p| drops(p, &[7.6, 20.6], 18.0, 3.6)),
        (Sky::Snow, None) => fill(SNOW, 18.0, 25.0, &|p| {
            [(9.0, 19.5), (14.0, 22.8), (19.0, 19.5)].map(|c| flake(p, c, 0.0)).into_iter().fold(f32::MAX, f32::min)
        }),
        (Sky::Drizzle | Sky::Rain | Sky::Storm | Sky::Snow, Some(t)) => {
            let (xs, length, pace): (&[f32], f32, f32) = match sky {
                Sky::Drizzle => (&[9.0, 14.0, 18.5], 2.0, 0.75),
                Sky::Rain => (&[7.5, 11.4, 15.3, 19.6], 4.4, 1.25),
                Sky::Storm => (&[7.6, 10.5, 21.0], 3.8, 1.35),
                _ => (&[8.5, 13.5, 18.8], 0.0, 0.32),
            };
            for (&x, k) in xs.iter().zip(0..) {
                let part = (t * pace + k as f32 * 0.37).fract();
                let (from, to) = (13.0, 26.5 - length);
                let top = from + (to - from) * part;
                // Memudar di dasar, sebelum melewati tepi ikonnya.
                let seen = ((1.0 - part) * 4.0).min(1.0);
                let fade = |c: u32| ((seen * 255.0) as u32) << 24 | c & 0xFF_FFFF;
                if length > 0.0 {
                    let colors = (fade(RAIN.0), fade(RAIN.1));
                    fill(colors, top, top + length, &|p| drops(p, &[x + 1.4 - part * 2.8], top, length));
                } else {
                    let centre = (x + (t * 1.3 + k as f32 * 2.0).sin() * 1.2, top);
                    fill((fade(SNOW.0), fade(SNOW.1)), top - 2.0, top + 2.0, &|p| flake(p, centre, t * 0.5 + k as f32));
                }
            }
        }
        _ => {}
    }
    let mut puff = |colors: Colors, x: f32, y: f32, s: f32| {
        fill(colors, y, y + 12.5 * s, &|p| cloud(((p.0 - x) / s, (p.1 - y) / s)) * s);
    };
    match sky {
        Sky::Clear => {}
        Sky::PartlyCloudy => puff(WHITE, 6.0 + drift.min(0.9), 11.5, 1.05),
        Sky::Cloudy => {
            puff(DARK, 9.5 - drift * 1.3, 5.0, 0.85);
            puff(WHITE, 2.0 + drift, 9.0, 1.1);
        }
        Sky::Fog => {
            puff(GREY, 4.0, 3.5, 1.0);
            let slide = swing(0.8, 2.4);
            fill(GREY, 18.5, 24.5, &|p| {
                let (high, low) = (slide, -slide);
                capsule(p, (5.0 + high, 19.5), (19.5 + high, 19.5), 1.0).min(capsule(p, (8.0 + low, 23.5), (22.5 + low, 23.5), 1.0))
            });
        }
        Sky::Drizzle => puff(WHITE, 4.0 + drift * 0.5, 3.5, 1.0),
        Sky::Rain => puff(GREY, 4.0 + drift * 0.5, 3.0, 1.0),
        Sky::Snow => puff(WHITE, 4.0 + drift * 0.5, 3.0, 1.0),
        Sky::Storm => {
            puff(DARK, 4.0, 2.5, 1.0);
            const ZIGZAG: [Point; 6] =
                [(15.6, 11.8), (10.4, 19.4), (13.7, 19.4), (12.0, 26.2), (18.2, 17.3), (14.7, 17.3)];
            // Dua kedipan tiap beberapa detik.
            let since = time.map_or(9.0, |t| t % 3.4);
            if (0.14..0.26).contains(&since) {
                return;
            }
            let bright = since < 0.45;
            // Garis tepi gelap tipis memisahkan petir dari awannya.
            fill((0x60303C58, 0x00303C58), 11.0, 20.0, &|p| polygon(p, &ZIGZAG) - 1.1);
            fill(if bright { (0xFFFFFFF6, BOLT.0) } else { BOLT }, 11.5, 26.5, &|p| polygon(p, &ZIGZAG) - if bright { 0.7 } else { 0.35 });
        }
        Sky::Unknown => puff(DARK, 4.0, 8.0, 1.0),
    }
}

/// Bintang empat sudut.
fn star(p: Point, (cx, cy): Point, size: f32) -> f32 {
    let (x, y) = ((p.0 - cx).abs(), (p.1 - cy).abs());
    (x.sqrt() + y.sqrt()).powi(2) - size * 1.9
}

/// Tetesan miring yang jatuh ke kiri bawah.
fn drops(p: Point, xs: &[f32], top: f32, length: f32) -> f32 {
    xs.iter().map(|&x| capsule(p, (x + 0.8, top), (x + 0.8 - length * 0.35, top + length), 0.95)).fold(f32::MAX, f32::min)
}

/// Kepingan salju: tiga garis bersilangan.
fn flake(p: Point, (cx, cy): Point, turn: f32) -> f32 {
    (0..3)
        .map(|i| {
            let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_3 + turn).sin_cos();
            capsule(p, (cx - cos * 1.9, cy - sin * 1.9), (cx + cos * 1.9, cy + sin * 1.9), 0.42)
        })
        .fold(f32::MAX, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_have_the_right_sign() {
        let square = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert_eq!(polygon((5.0, 5.0), &square), -5.0);
        assert_eq!(polygon((13.0, 5.0), &square), 3.0);
        assert_eq!(capsule((5.0, 3.0), (0.0, 0.0), (10.0, 0.0), 1.0), 2.0);
        assert!(cloud((10.0, 8.0)) < 0.0 && cloud((0.0, 0.0)) > 0.0);
    }

    /// Menyimpan semua ikon sebagai BMP: `SKY_SHEET=ikon.bmp cargo test -- --ignored sky_sheet`.
    #[test]
    #[ignore]
    fn sky_sheet() {
        let Ok(path) = std::env::var("SKY_SHEET") else { return };
        let skies = [
            Sky::Clear, Sky::PartlyCloudy, Sky::Cloudy, Sky::Fog, Sky::Drizzle, Sky::Rain, Sky::Snow, Sky::Storm,
        ];
        let (width, height) = (8 * 100, 270);
        let mut canvas = Canvas::new(width, height).unwrap();
        canvas.fill(Area::new(0.0, 0.0, width as f32, height as f32), 0.0, 0xFF202124);
        for (sky, i) in skies.into_iter().zip(0..) {
            let x = i as f32 * 100.0 + 8.0;
            draw(&mut canvas, Area::new(x, 8.0, 84.0, 84.0), sky, false, None);
            draw(&mut canvas, Area::new(x, 108.0, 84.0, 84.0), sky, true, None);
            draw(&mut canvas, Area::new(x + 8.0, 215.0, 28.0, 28.0), sky, false, None);
            draw(&mut canvas, Area::new(x + 48.0, 217.0, 21.0, 21.0), sky, true, None);
        }
        let mut out = b"BM".to_vec();
        let bytes = (width * height * 4) as u32;
        for value in [54 + bytes, 0, 54, 40, width as u32, -height as u32, 1 | 32 << 16, 0, bytes, 0, 0, 0, 0] {
            out.extend(value.to_le_bytes());
        }
        out.extend(canvas.pixels().into_iter().flat_map(u32::to_le_bytes));
        std::fs::write(path, out).unwrap();
    }
}
