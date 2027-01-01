//! Enam gaya hitung mundur Pomodoro, masing-masing dalam tiga tingkat kerincian.
//! Sengaja dibuat berbeda dari bentuk indikator CPU dan kawan-kawannya.

use crate::canvas::{Area, Canvas};
use crate::config::TimerStyle;
use crate::modules::{Detail, Timer};
use crate::render::{Face, Theme};
use crate::paint::is_bright;
use crate::sky::{blend, capsule, circle};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

/// Ukuran piringan dan tomat.
const DISC: f32 = 32.0;
const BLOCK_COUNT: usize = 10;
const CARD: (f32, f32) = (25.0, 30.0);
const SMALL_CARD: (f32, f32) = (21.0, 26.0);
const COLON: f32 = 7.0;

/// Hijau daun tomat.
const LEAF: (u32, u32) = (0xFF6FCF7C, 0xFF3E9B52);

impl Theme {
    pub fn timer_width(&self, t: &Timer) -> f32 {
        let time = |size| self.measure(Face::Strong, size, "00:00").max(self.measure(Face::Strong, size, &t.time));
        let phase = || self.measure(Face::Text, 11.0, "Fokus").max(self.measure(Face::Text, 11.0, "Rehat"));
        let dots = self.px(t.rounds as f32 * 8.0 - 3.0);
        match (t.style, t.detail) {
            (TimerStyle::Pill, Detail::Full) => self.px(46.0) + time(14.0).max(dots),
            (TimerStyle::Pill, Detail::Compact) => self.px(37.0) + time(13.0),
            (TimerStyle::Pill | TimerStyle::Dial | TimerStyle::Tomato, Detail::Mini) => self.px(DISC + 8.0),
            (TimerStyle::Dial, Detail::Full) => self.px(DISC + 19.0) + time(14.0).max(dots),
            (TimerStyle::Tomato, Detail::Full) => self.px(DISC + 19.0) + time(14.0).max(phase()),
            (TimerStyle::Dial | TimerStyle::Tomato, Detail::Compact) => self.px(DISC + 17.0) + time(13.0),
            (TimerStyle::Blocks, Detail::Full) => self.px(12.0) + (time(13.0) + self.px(10.0) + phase()).max(self.px(78.0)),
            (TimerStyle::Blocks, Detail::Compact) => self.px(12.0) + time(13.0).max(self.px(38.0)),
            (TimerStyle::Blocks, Detail::Mini) => self.px(36.0),
            (TimerStyle::Flip, Detail::Full) => self.px(12.0 + 2.0 * CARD.0 + COLON + 8.0) + phase(),
            (TimerStyle::Flip, Detail::Compact) => self.px(12.0 + 2.0 * SMALL_CARD.0 + COLON),
            (TimerStyle::Flip, Detail::Mini) => self.px(12.0 + SMALL_CARD.0),
            (TimerStyle::Plain, Detail::Full) => self.px(12.0) + time(16.0).max(phase() + self.px(8.0) + self.measure(Face::Text, 11.0, "8/8")),
            (TimerStyle::Plain, Detail::Compact) => self.px(12.0) + time(15.0),
            (TimerStyle::Plain, Detail::Mini) => self.px(12.0) + self.measure(Face::Strong, 15.0, ":88"),
        }
    }

    pub fn draw_timer(&self, canvas: &mut Canvas, t: &Timer, a: Area, hover: bool) {
        // Angka diredupkan selama timernya tidak berjalan.
        let ink = self.ink(if t.running { 0xFF } else { 0xA8 });
        let color = 0xFF00_0000 | t.color;
        let middle = a.y + a.h / 2.0;
        if hover && matches!(t.style, TimerStyle::Blocks | TimerStyle::Flip | TimerStyle::Plain) {
            canvas.fill(a, self.px(5.0), self.ink(0x1C));
        }
        // Tanda jeda atau putar menggantikan sebagian gambar saat ditunjuk mouse.
        let sign = |canvas: &mut Canvas, a: Area, size: f32| {
            canvas.text(self.font(Face::Icon, size), &t.hover_glyph.to_string(), a, 0xFFFFFFFF, DT_CENTER);
        };
        match t.style {
            TimerStyle::Pill => self.pill(canvas, t, a, hover),
            TimerStyle::Dial | TimerStyle::Tomato => {
                let radius = self.px(DISC / 2.0);
                let left = a.x + self.px(4.0);
                let centre = (left + radius, middle);
                let disc = Area::circle(centre.0, centre.1, radius);
                if t.style == TimerStyle::Dial {
                    self.dial(canvas, t, centre, radius);
                } else {
                    self.tomato(canvas, t, disc);
                }
                let number = Area { y: disc.y + if t.style == TimerStyle::Tomato { self.px(2.0) } else { 0.0 }, ..disc };
                if hover {
                    canvas.fill(disc, radius, 0x78000000);
                    sign(canvas, disc, 13.0);
                } else if t.detail == Detail::Mini {
                    canvas.text(self.font(Face::Strong, 12.0), &t.short, number, 0xFFFFFFFF, DT_CENTER);
                } else if !t.running {
                    canvas.text(self.font(Face::Icon, 11.0), "\u{E768}", number, 0xFFFFFFFF, DT_CENTER);
                }
                if t.detail == Detail::Mini {
                    return;
                }
                let x = left + 2.0 * radius + self.px(8.0);
                let column = Area::new(x, a.y, a.x + a.w - x, a.h);
                if t.detail == Detail::Compact {
                    canvas.text(self.font(Face::Strong, 13.0), &t.time, column, ink, DT_LEFT);
                    return;
                }
                let row = Area { y: middle - self.px(16.0), h: self.px(19.0), ..column };
                canvas.text(self.font(Face::Strong, 14.0), &t.time, row, ink, DT_LEFT);
                if t.style == TimerStyle::Dial {
                    self.round_dots(canvas, t, (x, middle + self.px(6.0)));
                } else {
                    let row = Area { y: middle + self.px(1.0), h: self.px(15.0), ..column };
                    canvas.text(self.font(Face::Text, 11.0), t.phase, row, self.ink(0xB4), DT_LEFT);
                }
            }
            TimerStyle::Blocks => {
                let inner = Area::new(a.x + self.px(6.0), a.y, a.w - self.px(12.0), a.h);
                let row = Area { y: middle - self.px(16.0), h: self.px(18.0), ..inner };
                let (label, align) = if t.detail == Detail::Mini { (&t.short, DT_CENTER) } else { (&t.time, DT_LEFT) };
                canvas.text(self.font(Face::Strong, 13.0), label, row, ink, align);
                if t.detail == Detail::Full {
                    canvas.text(self.font(Face::Text, 11.0), t.phase, row, self.ink(0xB4), DT_RIGHT);
                }
                let count = match t.detail {
                    Detail::Full => BLOCK_COUNT,
                    Detail::Compact => BLOCK_COUNT / 2,
                    Detail::Mini => 3,
                };
                let gap = self.px(2.0);
                let width = (inner.w - gap * (count - 1) as f32) / count as f32;
                for k in 0..count {
                    let block = Area::new(inner.x + (width + gap) * k as f32, middle + self.px(5.0), width, self.px(8.0));
                    canvas.fill(block, self.px(2.0), self.ink(0x26));
                    // Balok terakhir yang tersisa memudar sedikit demi sedikit.
                    let left = (t.level * count as f32 - k as f32).clamp(0.0, 1.0);
                    if left > 0.0 {
                        let alpha = (70.0 + 185.0 * left) as u32;
                        canvas.fill(block, self.px(2.0), alpha << 24 | t.color);
                    }
                }
            }
            TimerStyle::Flip => {
                let small = t.detail != Detail::Full;
                let (width, height) = if small { SMALL_CARD } else { CARD };
                let (width, height) = (self.px(width), self.px(height));
                let top = middle - height / 2.0 - self.px(1.5);
                let first = Area::new(a.x + self.px(6.0), top, width, height);
                let size = if small { 13.0 } else { 16.0 };
                let mut right = first.x + width;
                if t.detail == Detail::Mini {
                    self.flip_card(canvas, first, (0, &t.short), size, ink);
                } else {
                    let (minutes, seconds) = t.time.split_once(':').unwrap_or((&t.time, ""));
                    let second = Area { x: right + self.px(COLON), ..first };
                    self.flip_card(canvas, first, (0, minutes), size, ink);
                    self.flip_card(canvas, second, (1, seconds), size, ink);
                    for dy in [-4.0, 4.0] {
                        let dot = (right + self.px(COLON / 2.0), top + height / 2.0 + self.px(dy));
                        canvas.fill(Area::circle(dot.0, dot.1, self.px(1.4)), self.px(1.4), color);
                    }
                    right = second.x + width;
                }
                // Sisa waktu sebagai garis di bawah kartu.
                let line = Area::new(first.x, top + height + self.px(2.5), right - first.x, self.px(2.0));
                canvas.fill(line, line.h, self.ink(0x26));
                canvas.fill(Area { w: line.w * t.level, ..line }, line.h, color);
                if t.detail == Detail::Full {
                    let x = right + self.px(8.0);
                    let column = Area::new(x, middle - self.px(15.0), a.x + a.w - x, self.px(15.0));
                    canvas.text(self.font(Face::Text, 11.0), t.phase, column, self.ink(0xE0), DT_LEFT);
                    let round = format!("{}/{}", (t.done + 1).min(t.rounds), t.rounds);
                    let below = Area { y: middle, ..column };
                    canvas.text(self.font(Face::Text, 11.0), &round, below, self.ink(0x90), DT_LEFT);
                }
            }
            TimerStyle::Plain => {
                let inner = Area::new(a.x + self.px(6.0), a.y, a.w - self.px(6.0), a.h);
                let ink = if t.running { self.readable(t.color) } else { ink };
                match t.detail {
                    Detail::Full => {
                        let row = Area { y: middle - self.px(18.0), h: self.px(21.0), ..inner };
                        canvas.text(self.font(Face::Strong, 16.0), &t.time, row, ink, DT_LEFT);
                        let row = Area { y: middle + self.px(1.0), h: self.px(15.0), ..inner };
                        let round = format!("{}  {}/{}", t.phase, (t.done + 1).min(t.rounds), t.rounds);
                        canvas.text(self.font(Face::Text, 11.0), &round, row, self.ink(0xB4), DT_LEFT);
                    }
                    Detail::Compact => canvas.text(self.font(Face::Strong, 15.0), &t.time, inner, ink, DT_LEFT),
                    Detail::Mini => {
                        let whole = Area { w: a.w - self.px(12.0), ..inner };
                        canvas.text(self.font(Face::Strong, 15.0), &t.short, whole, ink, DT_CENTER);
                    }
                }
            }
        }
    }

    /// Warna pilihan pengguna untuk teks; digelapkan di taskbar terang supaya tetap terbaca.
    fn readable(&self, color: u32) -> u32 {
        if !self.is_light() {
            return 0xFF00_0000 | color;
        }
        let channel = |shift: u32| (color >> shift & 0xFF) * 7 / 10;
        0xFF00_0000 | channel(16) << 16 | channel(8) << 8 | channel(0)
    }

    /// Bagian yang sudah habis. Cukup gelap di taskbar terang supaya angka putihnya terbaca.
    fn hollow(&self) -> u32 {
        self.ink(if self.is_light() { 0x78 } else { 0x30 })
    }

    fn round_dots(&self, canvas: &mut Canvas, t: &Timer, (x, y): (f32, f32)) {
        for round in 0..t.rounds {
            let dot = Area::new(x + self.px(round as f32 * 8.0), y, self.px(5.0), self.px(5.0));
            let tint = if round < t.done { 0xFF00_0000 | t.color } else { self.ink(0x48) };
            canvas.fill(dot, self.px(2.5), tint);
        }
    }

    fn pill(&self, canvas: &mut Canvas, t: &Timer, a: Area, hover: bool) {
        let middle = a.y + a.h / 2.0;
        let height = self.px(if t.detail == Detail::Full { 34.0 } else { 28.0 });
        let pill = Area::new(a.x + 1.0, middle - height / 2.0, a.w - 2.0, height);
        let radius = height / 2.0;
        canvas.fill(pill, radius, self.ink(if hover { 0x2C } else { 0x1A }));
        canvas.fill_until(pill, radius, 0x6000_0000 | t.color, pill.x + pill.w * t.level);
        let glyph = if hover { t.hover_glyph } else { t.glyph };
        if t.detail == Detail::Mini {
            // Selama belum berjalan, yang ditampilkan tanda putar.
            if hover || !t.running {
                canvas.text(self.font(Face::Icon, 12.0), &glyph.to_string(), pill, self.ink(0xFF), DT_CENTER);
            } else {
                canvas.text(self.font(Face::Strong, 13.0), &t.short, pill, self.ink(0xFF), DT_CENTER);
            }
            return;
        }
        let full = t.detail == Detail::Full;
        let icon = Area::new(pill.x + self.px(if full { 10.0 } else { 8.0 }), pill.y, self.px(16.0), height);
        canvas.text(self.font(Face::Icon, if full { 14.0 } else { 12.0 }), &glyph.to_string(), icon, self.ink(0xFF), DT_CENTER);
        let left = icon.x + icon.w + self.px(if full { 7.0 } else { 4.0 });
        let column = Area::new(left, a.y, a.x + a.w - left, a.h);
        if full {
            let row = Area { y: middle - self.px(15.0), h: self.px(19.0), ..column };
            canvas.text(self.font(Face::Strong, 14.0), &t.time, row, self.ink(0xFF), DT_LEFT);
            self.round_dots(canvas, t, (left, middle + self.px(6.0)));
        } else {
            canvas.text(self.font(Face::Strong, 13.0), &t.time, column, self.ink(0xFF), DT_LEFT);
        }
    }

    /// Piringan yang menyusut, dengan dua belas garis menit di sekelilingnya.
    fn dial(&self, canvas: &mut Canvas, t: &Timer, (cx, cy): (f32, f32), radius: f32) {
        for tick in 0..12 {
            let angle = tick as f32 / 12.0 * std::f32::consts::TAU;
            let far = radius - self.px(1.0);
            let dot = Area::circle(cx + far * angle.sin(), cy - far * angle.cos(), self.px(0.9));
            canvas.fill(dot, self.px(0.9), self.ink(if tick % 3 == 0 { 0xC0 } else { 0x60 }));
        }
        let inside = radius - self.px(3.5);
        canvas.fill(Area::circle(cx, cy, inside), inside, self.hollow());
        canvas.ring((cx, cy), inside, inside, t.level, 0xFF00_0000 | t.color);
    }

    /// Tomat yang isinya berkurang dari atas.
    fn tomato(&self, canvas: &mut Canvas, t: &Timer, a: Area) {
        let u = a.w / 32.0;
        let body = |x: f32, y: f32| {
            let p = ((x - a.x) / u, (y - a.y) / u);
            blend(circle(p, (12.0, 18.6), 10.4), circle(p, (20.0, 18.6), 10.4), 5.0) * u
        };
        let light = |amount: u32| {
            let channel = |shift: u32| {
                let value = t.color >> shift & 0xFF;
                (value + (255 - value) * amount / 100) << shift
            };
            0xFF00_0000 | channel(16) | channel(8) | channel(0)
        };
        let (top, bottom) = (a.y + 7.0 * u, a.y + 30.0 * u);
        let whole = Area::new(a.x, top, a.w, bottom - top);
        let empty = self.hollow();
        canvas.shape(whole, (empty, empty), (top, bottom), body);
        let surface = bottom - (bottom - top) * t.level;
        let filled = |x: f32, y: f32| body(x, y).max(surface - y);
        canvas.shape(whole, (light(18), 0xFF00_0000 | t.color), (top, bottom), filled);
        let leaf = |x: f32, y: f32| {
            let p = ((x - a.x) / u, (y - a.y) / u);
            let tips = [(8.5, 9.4), (13.0, 12.2), (19.0, 12.2), (23.5, 9.4), (17.2, 2.6)];
            tips.map(|tip| capsule(p, (16.0, 7.6), tip, 1.25)).into_iter().fold(f32::MAX, f32::min) * u
        };
        canvas.shape(Area::new(a.x, a.y, a.w, 15.0 * u), LEAF, (a.y, a.y + 14.0 * u), leaf);
    }

    /// Menggambar kartu ke-`index`, sambil melipat kalau angkanya baru saja berganti.
    pub fn folding(&self, canvas: &mut Canvas, a: Area, (index, text): (usize, &str), draw: impl Fn(&mut Canvas, &str)) {
        match self.fold.as_ref().and_then(|f| Some((f.old.get(index)?, f.progress))) {
            Some((old, progress)) if old != text => canvas.flap(a, progress, |c| draw(c, old), |c| draw(c, text)),
            _ => draw(canvas, text),
        }
    }

    fn flip_card(&self, canvas: &mut Canvas, a: Area, card: (usize, &str), size: f32, ink: u32) {
        self.folding(canvas, a, card, |canvas, text| self.still_card(canvas, a, text, size, ink));
    }

    fn still_card(&self, canvas: &mut Canvas, a: Area, text: &str, size: f32, ink: u32) {
        let radius = self.px(4.0);
        let colors = if self.is_light() { (0xFFFDFDFE, 0xFFE9EBF0) } else { (0xFF3A3C44, 0xFF26272D) };
        canvas.gradient(a, radius, colors, (a.y, a.y + a.h));
        let ink = match canvas.dyed(colors.0) {
            same if same == colors.0 => ink,
            new if is_bright(new) => 0xFF1A_1B20,
            _ => 0xFFFF_FFFF,
        };
        canvas.text(self.font(Face::Strong, size), text, a, ink, DT_CENTER);
        // Engsel di tengah kartu.
        let seam = Area::new(a.x, a.y + a.h / 2.0 - self.px(0.5), a.w, self.px(1.0));
        canvas.fill(seam, 0.0, if self.is_light() { 0x30000000 } else { 0x90000000 });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::Element;
    use crate::modules::pomodoro::{KINDS, STYLES};

    fn timer(style: TimerStyle, detail: Detail, level: f32, running: bool) -> Timer {
        Timer {
            style,
            detail,
            glyph: if running { '\u{E916}' } else { '\u{E768}' },
            hover_glyph: '\u{E769}',
            time: "17:42".into(),
            short: "18".into(),
            phase: "Fokus",
            level,
            rounds: 4,
            done: 1,
            running,
            color: 0xFF7A5C,
            action: 0,
        }
    }

    #[test]
    fn every_style_gets_narrower_with_less_detail() {
        let theme = Theme::new(96, false);
        for (style, (_, name)) in KINDS.into_iter().zip(STYLES) {
            let widths = [Detail::Full, Detail::Compact, Detail::Mini].map(|d| theme.timer_width(&timer(style, d, 0.7, true)));
            assert!(widths[0] > widths[1] && widths[1] > widths[2] && widths[2] <= 40.0, "{name}: {widths:?}");
        }
    }

    /// Gambar kartu di tengah pergantian dari `old`, dicampur dengan warna taskbar.
    fn folded(light: bool, detail: Detail, old: &[&str], progress: f32) -> (usize, Vec<u32>) {
        let mut theme = Theme::new(192, light);
        theme.fold = Some(crate::render::Fold { old: old.iter().map(|s| s.to_string()).collect(), progress });
        let mut canvas = Canvas::new(8, 8).unwrap();
        let elements = [Element::Timer(timer(TimerStyle::Flip, detail, 0.7, true))];
        let width = theme.widths(&elements, 1.0).ideal;
        theme.paint(&mut canvas, &elements, (width, 96), 1.0, None).unwrap();
        (width as usize, canvas.pixels())
    }

    #[test]
    fn cards_fold_from_the_old_number_to_the_new_one() {
        for light in [false, true] {
            let old = ["17", "43"];
            let still = folded(light, Detail::Full, &["17", "42"], 0.0).1;
            let steps: Vec<_> = [0.25, 0.5, 0.75].map(|p| folded(light, Detail::Full, &old, p).1).into();
            assert!(steps.iter().all(|s| *s != still) && steps[0] != steps[1] && steps[1] != steps[2]);
            assert!(folded(light, Detail::Full, &old, 1.0).1 == still, "berakhir di angka baru");
            // Alpha tidak boleh lebih kecil dari warnanya, karena Windows menganggapnya cahaya.
            assert!(steps.iter().flatten().all(|p| [16, 8, 0].iter().all(|s| p >> s & 0xFF <= p >> 24)));
        }
    }

    /// Urutan animasinya berjajar: `cargo test fold_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn fold_sheet() {
        for (light, name) in [(false, "gelap"), (true, "terang")] {
            let steps: Vec<_> = (0..=8).map(|k| folded(light, Detail::Full, &["18", "00"], k as f32 / 8.0)).collect();
            let back: u32 = if light { 0xEEEFF3 } else { 0x1C1D20 };
            let mut text = String::from("P3\n");
            text += &format!("{} 96\n255\n", steps.iter().map(|s| s.0).sum::<usize>());
            for y in 0..96 {
                for p in steps.iter().flat_map(|(w, pixels)| &pixels[y * w..(y + 1) * w]) {
                    for s in [16, 8, 0] {
                        let value = (p >> s & 0xFF) + (back >> s & 0xFF) * (255 - (p >> 24)) / 255;
                        text += &format!("{} ", value.min(255));
                    }
                }
            }
            std::fs::write(std::env::temp_dir().join(format!("lipat-{name}.ppm")), text).unwrap();
        }
    }

    /// Menggambar semua gaya ke satu BMP untuk dilihat mata: `cargo test timer_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn timer_sheet() {
        let mut sheet: Vec<Vec<u32>> = Vec::new();
        for light in [false, true] {
            let theme = Theme::new(192, light);
            let mut canvas = Canvas::new(8, 8).unwrap();
            let back = if light { 0xEEEFF3 } else { 0x1C1D20 };
            for style in KINDS {
                let mut rows = vec![Vec::new(); 96];
                for (level, running, hover) in [(0.7, true, None), (0.25, true, None), (1.0, false, None), (0.7, true, Some(0))] {
                    for detail in [Detail::Full, Detail::Compact, Detail::Mini] {
                        let elements = [Element::Timer(timer(style, detail, level, running))];
                        let width = theme.widths(&elements, 1.0).ideal;
                        theme.paint(&mut canvas, &elements, (width, 96), 1.0, hover).unwrap();
                        for (row, line) in rows.iter_mut().zip(canvas.pixels().chunks(width as usize)) {
                            row.extend(line.iter().map(|&p| {
                                let keep = 255 - (p >> 24);
                                [16, 8, 0].iter().fold(0, |sum, s| sum | ((p >> s & 0xFF) + (back >> s & 0xFF) * keep / 255).min(255) << s)
                            }));
                            row.resize(row.len() + 10, back);
                        }
                    }
                }
                sheet.extend(rows);
            }
        }
        let width = sheet.iter().map(Vec::len).max().unwrap();
        let mut bmp = b"BM".to_vec();
        let height = sheet.len();
        for value in [54 + width * height * 4, 0, 54, 40, width, height, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            bmp.extend((value as u32).to_le_bytes());
        }
        for mut row in sheet.into_iter().rev() {
            row.resize(width, 0);
            bmp.extend(row.iter().flat_map(|p| p.to_le_bytes()));
        }
        std::fs::write(std::env::temp_dir().join("timer.bmp"), bmp).unwrap();
    }
}
