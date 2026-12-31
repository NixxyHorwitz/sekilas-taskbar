//! Bitmap ARGB dengan tepi halus, jadi latar taskbar tetap terlihat di belakang widget.

use crate::cover::Picture;
use std::ffi::c_void;
use windows::Win32::Foundation::{COLORREF, RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn circle(cx: f32, cy: f32, radius: f32) -> Self {
        Self::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0)
    }

    fn rect(self) -> RECT {
        RECT {
            left: self.x.round() as i32,
            top: self.y.round() as i32,
            right: (self.x + self.w).round() as i32,
            bottom: (self.y + self.h).round() as i32,
        }
    }
}

/// Menggelapkan piksel premultiplied tanpa mengubah alphanya.
fn dim(pixel: u32, light: f32) -> u32 {
    let part = |shift: u32| (((pixel >> shift & 0xFF) as f32 * light).round() as u32) << shift;
    pixel & 0xFF00_0000 | part(16) | part(8) | part(0)
}

/// Campuran dua baris bersebelahan, lalu ditumpuk di atas `below` sebesar `cover`.
fn mix_pixels(first: u32, next: u32, part: f32, cover: f32, below: u32) -> u32 {
    let channel = |shift: u32| {
        let [a, b, c] = [first, next, below].map(|p| (p >> shift & 0xFF) as f32);
        (((a + (b - a) * part) * cover + c * (1.0 - cover)).round() as u32) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// Satu permukaan gambar 32-bit dengan alpha premultiplied.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *mut u32,
}

impl Surface {
    fn new(width: i32, height: i32) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels: *mut c_void = std::ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut pixels, None, 0).ok()?;
            let dc = CreateCompatibleDC(None);
            let previous = SelectObject(dc, bitmap);
            Some(Self { dc, bitmap, previous, pixels: pixels.cast() })
        }
    }
}

/// GDI tidak menulis alpha, dan huruf kecilnya dipaksa pas ke kisi piksel sehingga terlihat
/// kasar. Karena itu teks digambar `OVERSAMPLE` kali lebih besar di sini, lalu dirata-rata.
struct Mask {
    surface: Surface,
    width: i32,
    height: i32,
}

/// Font untuk [`Canvas::text`] harus dibuat sebesar ini kali ukuran sebenarnya.
pub const OVERSAMPLE: i32 = 3;

impl Mask {
    fn new(width: i32, height: i32) -> Option<Self> {
        Some(Self { surface: Surface::new(width, height)?, width, height })
    }

    fn reserve(&mut self, width: i32, height: i32) -> Option<()> {
        if width > self.width || height > self.height {
            *self = Self::new(width.max(self.width), height.max(self.height))?;
        }
        Some(())
    }

    /// Cakupan satu piksel layar, 0.0 sampai 1.0.
    fn coverage(&self, x: i32, y: i32) -> f32 {
        let mut sum = 0;
        for row in 0..OVERSAMPLE {
            let start = ((y * OVERSAMPLE + row) * self.width + x * OVERSAMPLE) as usize;
            // Aman: pemanggil hanya meminta piksel di dalam area yang sudah dipesan.
            sum += (0..OVERSAMPLE as usize)
                .map(|i| unsafe { *self.surface.pixels.add(start + i) } >> 8 & 0xFF)
                .sum::<u32>();
        }
        sum as f32 / (255 * OVERSAMPLE * OVERSAMPLE) as f32
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap);
        }
    }
}

pub struct Canvas {
    out: Surface,
    /// Tempat menggambar teks putih, yang lalu diperkecil menjadi cakupan.
    mask: Mask,
    /// Lebar bitmap sebenarnya, bisa lebih besar dari `width` karena dipakai ulang.
    stride: i32,
    rows: i32,
    width: i32,
    height: i32,
    /// Baris yang boleh digambar, untuk daftar yang bisa digulir.
    clip: (i32, i32),
}

impl Canvas {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        let (out, mask) = (Surface::new(width, height)?, Mask::new(256, 64)?);
        Some(Self { out, mask, stride: width, rows: height, width, height, clip: (0, height) })
    }

    /// Mengosongkan kanvas untuk gambar berikutnya. Bitmap baru hanya dibuat kalau kurang besar.
    pub fn reset(&mut self, width: i32, height: i32) -> Option<()> {
        if width > self.stride || height > self.rows {
            *self = Self::new(width.max(self.stride), height.max(self.rows))?;
        }
        (self.width, self.height, self.clip) = (width, height, (0, height));
        for y in 0..height {
            self.row(y).fill(0);
        }
        Some(())
    }

    /// Membatasi gambar berikutnya ke baris-baris `a`. `None` mencabut batasnya.
    pub fn set_clip(&mut self, a: Option<Area>) {
        self.clip = a.map_or((0, self.height), |a| {
            let r = a.rect();
            (r.top.clamp(0, self.height), r.bottom.clamp(0, self.height))
        });
    }

    /// Salinan piksel sebagai ARGB premultiplied, baris demi baris.
    pub fn pixels(&mut self) -> Vec<u32> {
        (0..self.height).flat_map(|y| self.row(y).to_vec()).collect()
    }

    fn row(&mut self, y: i32) -> &mut [u32] {
        // Aman: `y` selalu di bawah `height`, dan `width` tidak pernah melebihi `stride`.
        unsafe {
            let start = self.out.pixels.add((y * self.stride) as usize);
            std::slice::from_raw_parts_mut(start, self.width as usize)
        }
    }

    pub fn dc(&self) -> HDC {
        self.out.dc
    }

    pub fn size(&self) -> SIZE {
        SIZE { cx: self.width, cy: self.height }
    }

    fn blend(&mut self, x: i32, y: i32, color: u32, coverage: f32) {
        let alpha = (color >> 24) as f32 / 255.0 * coverage;
        if alpha <= 0.0 {
            return;
        }
        // Pemanggil selalu membatasi koordinat ke ukuran kanvas.
        let pixel = unsafe { &mut *self.out.pixels.add((y * self.stride + x) as usize) };
        let mix = |shift: u32, source: f32| {
            let below = (*pixel >> shift & 0xFF) as f32;
            ((source * alpha + below * (1.0 - alpha)).round() as u32).min(255) << shift
        };
        *pixel = mix(24, 255.0)
            | mix(16, (color >> 16 & 0xFF) as f32)
            | mix(8, (color >> 8 & 0xFF) as f32)
            | mix(0, (color & 0xFF) as f32);
    }

    /// Menggambar tiap piksel di dalam `a`; `paint` memberi warna dan cakupannya.
    fn shade(&mut self, a: Area, paint: impl Fn(f32, f32) -> (u32, f32)) {
        let left = (a.x.floor() as i32).max(0);
        let top = (a.y.floor() as i32).max(self.clip.0);
        let right = ((a.x + a.w).ceil() as i32).min(self.width);
        let bottom = ((a.y + a.h).ceil() as i32).min(self.clip.1);
        for y in top..bottom {
            for x in left..right {
                let (color, coverage) = paint(x as f32 + 0.5, y as f32 + 0.5);
                self.blend(x, y, color, coverage.clamp(0.0, 1.0));
            }
        }
    }

    pub fn fill(&mut self, a: Area, radius: f32, color: u32) {
        self.fill_until(a, radius, color, f32::MAX);
    }

    /// Seperti `fill`, tapi hanya sampai koordinat x tertentu.
    pub fn fill_until(&mut self, a: Area, radius: f32, color: u32, right: f32) {
        if a.w > 0.0 && a.h > 0.0 {
            self.shade(a, |x, y| (color, rounded(a, radius, x, y) * (right - x + 0.5).clamp(0.0, 1.0)));
        }
    }

    /// Kartu jam lipat di tengah pergantian angkanya. Paruh atas kartu lama jatuh ke depan sampai
    /// rebah di engselnya, lalu paruh bawah kartu baru mendarat menutupi yang lama.
    pub fn flap(&mut self, a: Area, progress: f32, old: impl FnOnce(&mut Self), new: impl FnOnce(&mut Self)) {
        let (left, right) = ((a.x.floor() as i32).max(0), ((a.x + a.w).ceil() as i32).min(self.width));
        let (top, bottom) = ((a.y.floor() as i32).max(0), ((a.y + a.h).ceil() as i32).min(self.height));
        if left >= right || top >= bottom {
            return;
        }
        let columns = left as usize..right as usize;
        let copy = |canvas: &mut Self| -> Vec<Vec<u32>> { (top..bottom).map(|y| canvas.row(y)[columns.clone()].to_vec()).collect() };
        let base = copy(self);
        old(self);
        let before = copy(self);
        for (y, row) in (top..bottom).zip(&base) {
            self.row(y)[columns.clone()].copy_from_slice(row);
        }
        new(self);
        let after = copy(self);

        let hinge = a.y + a.h / 2.0;
        // Tegak lurus dengan layar berarti lebarnya nol.
        let open = (progress.clamp(0.0, 1.0) * std::f32::consts::PI).cos();
        let falling = open > 0.0;
        let open = open.abs();
        let flap = if falling { &before } else { &after };
        for (k, y) in (top..bottom).enumerate() {
            let from_hinge = y as f32 + 0.5 - hinge;
            let above = from_hinge < 0.0;
            let still = if above { &after[k] } else { &before[k] };
            // Baris kartu yang jatuh di baris ini, setelah dipipihkan ke arah engsel.
            let reach = a.h / 2.0 * open - from_hinge.abs();
            let line = (above == falling && reach > 0.0)
                .then(|| hinge + from_hinge / open - 0.5 - top as f32)
                .map(|at| at.clamp(0.0, flap.len() as f32 - 1.0));
            // Makin tegak kartunya, makin gelap mukanya. Bayangannya jatuh ke kartu di baliknya saja.
            let shade = if falling { 0.68 + 0.32 * open } else { 0.8 + 0.2 * open };
            let shadow = if above == falling { 0.88 + 0.12 * (1.0 - open) } else { 1.0 };
            let row = &mut self.row(y)[columns.clone()];
            for (x, pixel) in row.iter_mut().enumerate() {
                *pixel = match line {
                    Some(at) => {
                        let (first, part) = (at as usize, at.fract());
                        let next = (first + 1).min(flap.len() - 1);
                        mix_pixels(dim(flap[first][x], shade), dim(flap[next][x], shade), part, reach.min(1.0), still[x])
                    }
                    None => dim(still[x], shadow),
                };
            }
        }
    }

    /// Gambar persegi dengan sudut membulat.
    pub fn picture(&mut self, a: Area, radius: f32, picture: &Picture) {
        let side = picture.side as usize;
        self.shade(a, |x, y| {
            // Rata-rata empat titik per piksel, supaya tetap halus saat diperkecil.
            let mut sum = [0u32; 4];
            for (dx, dy) in [(-0.25, -0.25), (0.25, -0.25), (-0.25, 0.25), (0.25, 0.25)] {
                let at = |value: f32, from: f32, size: f32| {
                    (((value - from) / size * side as f32) as usize).min(side - 1)
                };
                let pixel = picture.pixels[at(y + dy, a.y, a.h) * side + at(x + dx, a.x, a.w)];
                for (total, shift) in sum.iter_mut().zip([0, 8, 16, 24]) {
                    *total += pixel >> shift & 0xFF;
                }
            }
            let color = 0xFF00_0000 | (sum[2] / 4) << 16 | (sum[1] / 4) << 8 | sum[0] / 4;
            (color, rounded(a, radius, x, y))
        });
    }

    /// Bayangan lembut di sekeliling `a`.
    pub fn shadow(&mut self, a: Area, radius: f32, blur: f32, color: u32) {
        let outer = Area::new(a.x - blur, a.y - blur, a.w + 2.0 * blur, a.h + 2.0 * blur);
        self.shade(outer, |x, y| {
            let far = (distance(a, radius, x, y) / blur).clamp(0.0, 1.0);
            (color, (1.0 - far) * (1.0 - far))
        });
    }

    /// Lima bilah melengkung di dalam rumah kipas. `turn` adalah posisi putaran, 0.0 sampai 1.0.
    pub fn fan(&mut self, (cx, cy): (f32, f32), radius: f32, turn: f32, color: u32, frame: u32) {
        const BLADES: f32 = 5.0;
        const FILLED: f32 = 0.6;
        let tau = std::f32::consts::TAU;
        self.ring((cx, cy), radius, radius * 0.1, 1.0, frame);
        let (hub, tip) = (radius * 0.24, radius * 0.82);
        self.shade(Area::circle(cx, cy, radius), |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let r = dx.hypot(dy);
            let angle = dx.atan2(-dy) / tau - turn - 0.16 * r / radius;
            let along = (angle * BLADES).rem_euclid(1.0);
            // Jarak ke tepi bilah terdekat, dalam piksel.
            let edge = along.min(FILLED - along) * tau * r / BLADES;
            let blade = (edge + 0.5).clamp(0.0, 1.0) * (tip - r + 0.5).clamp(0.0, 1.0);
            (color, blade.max((hub - r + 0.5).clamp(0.0, 1.0)))
        });
    }

    /// Warna bergradasi dari atas ke bawah, dihitung terhadap rentang `span` supaya
    /// beberapa bentuk yang bertumpuk terlihat menyatu.
    pub fn gradient(&mut self, a: Area, radius: f32, colors: (u32, u32), span: (f32, f32)) {
        self.shade(a, |x, y| (mix(colors, span, y), rounded(a, radius, x, y)));
    }

    /// Bentuk bebas di dalam `a`, dari jarak ke tepinya dalam piksel (negatif di dalam).
    pub fn shape(&mut self, a: Area, colors: (u32, u32), span: (f32, f32), distance: impl Fn(f32, f32) -> f32) {
        self.shade(a, |x, y| {
            let coverage = 0.5 - distance(x, y);
            (if coverage > 0.0 { mix(colors, span, y) } else { 0 }, coverage)
        });
    }

    /// Seperti `fill`, tapi hanya dari koordinat y tertentu ke bawah.
    pub fn fill_from(&mut self, a: Area, radius: f32, color: u32, top: f32) {
        self.shade(a, |x, y| (color, rounded(a, radius, x, y) * (y - top + 0.5).clamp(0.0, 1.0)));
    }

    /// Busur dengan ujung bulat. `from` dan `sweep` dalam putaran, dihitung dari jam 12.
    pub fn arc(&mut self, (cx, cy): (f32, f32), radius: f32, thickness: f32, from: f32, sweep: f32, color: u32) {
        let tau = std::f32::consts::TAU;
        let middle = radius - thickness / 2.0;
        let tip = |turn: f32| (cx + (turn * tau).sin() * middle, cy - (turn * tau).cos() * middle);
        let (start, end) = (tip(from), tip(from + sweep));
        self.shade(Area::circle(cx, cy, radius + 1.0), |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let along = (dx.atan2(-dy) / tau - from).rem_euclid(1.0);
            let far = if along <= sweep {
                (dx.hypot(dy) - middle).abs()
            } else {
                (x - start.0).hypot(y - start.1).min((x - end.0).hypot(y - end.1))
            };
            (color, 0.5 + thickness / 2.0 - far)
        });
    }

    /// Busur searah jarum jam dari posisi jam 12.
    pub fn ring(&mut self, (cx, cy): (f32, f32), radius: f32, thickness: f32, fraction: f32, color: u32) {
        let end = fraction.clamp(0.0, 1.0) * std::f32::consts::TAU;
        self.shade(Area::circle(cx, cy, radius), |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let distance = dx.hypot(dy);
            let band = thickness / 2.0 - (distance - radius + thickness / 2.0).abs() + 0.5;
            let angle = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
            let sweep = if fraction >= 1.0 { 1.0 } else { ((end - angle) * distance + 0.5).clamp(0.0, 1.0) };
            (color, band.clamp(0.0, 1.0) * sweep)
        });
    }

    /// Satu baris teks, rata tengah secara vertikal di dalam `a`.
    pub fn text(&mut self, font: HFONT, text: &str, a: Area, color: u32, format: DRAW_TEXT_FORMAT) {
        self.write(font, text, a, color, format | DT_SINGLELINE | DT_VCENTER);
    }

    /// Teks panjang yang dilipat selebar `a`.
    pub fn paragraph(&mut self, font: HFONT, text: &str, a: Area, color: u32) {
        self.write(font, text, a, color, DT_WORDBREAK | DT_EDITCONTROL);
    }

    fn write(&mut self, font: HFONT, text: &str, a: Area, color: u32, format: DRAW_TEXT_FORMAT) {
        let area = a.rect();
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let (left, right) = (area.left.max(0), area.right.min(self.width));
        let (top, bottom) = (area.top.max(self.clip.0), area.bottom.min(self.clip.1));
        // DrawTextW bisa membaca memori liar kalau teksnya kosong.
        if left >= right || top >= bottom || text.is_empty() {
            return;
        }
        let (wide, tall) = (width * OVERSAMPLE, height * OVERSAMPLE);
        if self.mask.reserve(wide, tall).is_none() {
            return;
        }
        let mut units: Vec<u16> = text.encode_utf16().collect();
        let surface = &self.mask.surface;
        unsafe {
            for y in 0..tall {
                std::ptr::write_bytes(surface.pixels.add((y * self.mask.width) as usize), 0, wide as usize);
            }
            let previous = SelectObject(surface.dc, font);
            SetBkMode(surface.dc, TRANSPARENT);
            SetTextColor(surface.dc, COLORREF(0xFFFFFF));
            let mut large = RECT { left: 0, top: 0, right: wide, bottom: tall };
            DrawTextW(surface.dc, &mut units, &mut large, format | DT_NOPREFIX);
            SelectObject(surface.dc, previous);
            let _ = GdiFlush();
        }
        for y in top..bottom {
            for x in left..right {
                let coverage = self.mask.coverage(x - area.left, y - area.top);
                if coverage > 0.0 {
                    self.blend(x, y, color, coverage);
                }
            }
        }
    }

    /// Piksel dengan alpha 0 tembus klik. Alpha 1 tidak terlihat, tapi tetap menerima mouse.
    pub fn make_clickable(&mut self) {
        for y in 0..self.height {
            for pixel in self.row(y).iter_mut().filter(|p| **p >> 24 == 0) {
                *pixel = 0x0100_0000;
            }
        }
    }
}

/// Warna gradasi atas ke bawah pada baris `y`.
fn mix((top, bottom): (u32, u32), span: (f32, f32), y: f32) -> u32 {
    let t = ((y - span.0) / (span.1 - span.0)).clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let (from, to) = ((top >> shift & 0xFF) as f32, (bottom >> shift & 0xFF) as f32);
        ((from + (to - from) * t).round() as u32) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// Cakupan piksel oleh persegi bersudut bulat.
fn rounded(a: Area, radius: f32, x: f32, y: f32) -> f32 {
    (0.5 - distance(a, radius, x, y)).clamp(0.0, 1.0)
}

/// Jarak ke tepi persegi bersudut bulat; negatif di dalamnya.
fn distance(a: Area, radius: f32, x: f32, y: f32) -> f32 {
    let radius = radius.min(a.w / 2.0).min(a.h / 2.0);
    let dx = (x - a.x - a.w / 2.0).abs() - a.w / 2.0 + radius;
    let dy = (y - a.y - a.h / 2.0).abs() - a.h / 2.0 + radius;
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_cover_their_inside_only() {
        let square = Area::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(rounded(square, 0.0, 5.0, 5.0), 1.0);
        assert_eq!(rounded(square, 0.0, 0.5, 0.5), 1.0);
        assert_eq!(rounded(square, 5.0, 0.5, 0.5), 0.0);
        assert_eq!(rounded(square, 0.0, 12.0, 5.0), 0.0);
    }
}
