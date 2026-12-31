//! Ikon cuaca. Tiap bentuk dihitung dari jarak ke tepinya, jadi halus di ukuran berapa pun.

use crate::canvas::{Area, Canvas};
use crate::modules::Sky;

type Point = (f32, f32);
type Colors = (u32, u32);

const SUN: Colors = (0xFFFFE27A, 0xFFFF9F1C);
const MOON: Colors = (0xFFFFF3C4, 0xFFF2C65A);
const WHITE: Colors = (0xFFFFFFFF, 0xFFC3D4F2);
const GREY: Colors = (0xFFDCE4F2, 0xFF93A4C3);
const DARK: Colors = (0xFF9FAECB, 0xFF5D6C8E);
const BOLT: Colors = (0xFFFFEB70, 0xFFFFA51F);
const RAIN: Colors = (0xFF8AD0FF, 0xFF2F8BFF);
const SNOW: Colors = (0xFFFFFFFF, 0xFFD5E8FF);

pub fn circle((x, y): Point, (cx, cy): Point, r: f32) -> f32 {
    (x - cx).hypot(y - cy) - r
}

/// Garis tebal dengan ujung bulat.
pub fn capsule((x, y): Point, a: Point, b: Point, r: f32) -> f32 {
    let (px, py, bx, by) = (x - a.0, y - a.1, b.0 - a.0, b.1 - a.1);
    let along = ((px * bx + py * by) / (bx * bx + by * by)).clamp(0.0, 1.0);
    (px - bx * along).hypot(py - by * along) - r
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
fn cloud(p: Point) -> f32 {
    let base = capsule(p, (3.7, 8.8), (16.3, 8.8), 3.7);
    let puffs = blend(circle(p, (7.0, 6.2), 4.3), circle(p, (12.4, 5.3), 5.3), 1.2);
    blend(base, puffs, 1.4)
}

/// Menggambar dalam kotak 28 x 28 yang diperbesar ke `a`.
pub fn draw(canvas: &mut Canvas, a: Area, sky: Sky, night: bool) {
    let u = a.w / 28.0;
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
            return;
        }
        let (inner, outer) = (r * 1.32, r * 1.58);
        fill(SUN, cy - outer, cy + outer, &|p| {
            // Delapan sinar, cukup hitung yang terdekat.
            let step = std::f32::consts::FRAC_PI_4;
            let angle = ((p.1 - cy).atan2(p.0 - cx) / step).round() * step;
            let ray = |d: f32| (cx + angle.cos() * d, cy + angle.sin() * d);
            circle(p, centre, r).min(capsule(p, ray(inner), ray(outer), r * 0.13))
        });
    };
    match sky {
        Sky::Clear => return light((14.0, 14.0), 7.6),
        Sky::PartlyCloudy => light((10.5, 10.5), 5.6),
        _ => {}
    }
    let mut puff = |colors: Colors, x: f32, y: f32, s: f32| {
        fill(colors, y, y + 12.5 * s, &|p| cloud(((p.0 - x) / s, (p.1 - y) / s)) * s);
    };
    match sky {
        Sky::Clear => {}
        Sky::PartlyCloudy => puff(WHITE, 6.0, 11.5, 1.05),
        Sky::Cloudy => {
            puff(DARK, 9.5, 5.0, 0.85);
            puff(WHITE, 2.0, 9.0, 1.1);
        }
        Sky::Fog => {
            puff(GREY, 4.0, 3.5, 1.0);
            fill(GREY, 18.5, 24.5, &|p| {
                capsule(p, (5.0, 19.5), (19.5, 19.5), 1.0).min(capsule(p, (9.0, 23.5), (23.5, 23.5), 1.0))
            });
        }
        Sky::Drizzle => {
            puff(WHITE, 4.0, 3.5, 1.0);
            fill(RAIN, 18.0, 23.5, &|p| drops(p, &[10.5, 17.0], 18.8, 2.6));
        }
        Sky::Rain => {
            puff(GREY, 4.0, 3.0, 1.0);
            fill(RAIN, 17.5, 25.5, &|p| drops(p, &[8.5, 14.0, 19.5], 18.2, 5.6));
        }
        Sky::Snow => {
            puff(WHITE, 4.0, 3.0, 1.0);
            fill(SNOW, 18.0, 25.0, &|p| {
                [(9.0, 19.5), (14.0, 22.8), (19.0, 19.5)].map(|c| flake(p, c)).into_iter().fold(f32::MAX, f32::min)
            });
        }
        Sky::Storm => {
            puff(DARK, 4.0, 2.5, 1.0);
            fill(RAIN, 17.5, 24.0, &|p| drops(p, &[7.6, 20.6], 18.0, 3.6));
            const ZIGZAG: [Point; 6] =
                [(15.6, 11.8), (10.4, 19.4), (13.7, 19.4), (12.0, 26.2), (18.2, 17.3), (14.7, 17.3)];
            // Garis tepi gelap tipis memisahkan petir dari awannya.
            fill((0x60303C58, 0x00303C58), 11.0, 20.0, &|p| polygon(p, &ZIGZAG) - 1.1);
            fill(BOLT, 11.5, 26.5, &|p| polygon(p, &ZIGZAG) - 0.35);
        }
        Sky::Unknown => puff(DARK, 4.0, 8.0, 1.0),
    }
}

/// Tetesan miring yang jatuh ke kiri bawah.
fn drops(p: Point, xs: &[f32], top: f32, length: f32) -> f32 {
    xs.iter().map(|&x| capsule(p, (x + 0.8, top), (x + 0.8 - length * 0.35, top + length), 0.95)).fold(f32::MAX, f32::min)
}

/// Kepingan salju: tiga garis bersilangan.
fn flake(p: Point, (cx, cy): Point) -> f32 {
    (0..3)
        .map(|i| {
            let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_3).sin_cos();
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
            draw(&mut canvas, Area::new(x, 8.0, 84.0, 84.0), sky, false);
            draw(&mut canvas, Area::new(x, 108.0, 84.0, 84.0), sky, true);
            draw(&mut canvas, Area::new(x + 8.0, 215.0, 28.0, 28.0), sky, false);
            draw(&mut canvas, Area::new(x + 48.0, 217.0, 21.0, 21.0), sky, true);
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
