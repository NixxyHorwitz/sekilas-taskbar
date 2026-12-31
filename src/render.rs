//! Mengukur dan menggambar elemen modul.

use crate::canvas::{Area, Canvas, OVERSAMPLE};
use crate::config::{Look, Shape};
use crate::modules::Element;
use crate::sky;
use crate::cover::Cover;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::core::w;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Text,
    Strong,
    Icon,
}

pub struct Theme {
    dpi: u32,
    light: bool,
    fonts: RefCell<HashMap<(Face, i32), HFONT>>,
    /// Dipakai khusus untuk mengukur teks.
    dc: HDC,
    /// Posisi putaran kipas, 0.0 sampai 1.0.
    pub turn: f32,
    /// Ukuran modul yang sedang digambar, terhadap ukuran normalnya.
    zoom: Cell<f32>,
}

/// Lebar ideal, dan lebar terkecil yang teksnya masih terbaca.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    pub ideal: i32,
    pub readable: i32,
}

/// Bagian widget yang bisa diklik.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub left: i32,
    pub right: i32,
    pub action: u32,
}

/// Biru ikon Sekilas.
pub const BRAND: u32 = 0xFF1A6DFF;
const PAD: f32 = 6.0;
/// Ikon elemen `Info` beserta jarak ke teksnya.
const ICON_COLUMN: f32 = 26.0;
const FAN_SIZE: f32 = 24.0;
const COVER_SIZE: f32 = 32.0;
const SHORTEST_TEXT: f32 = 60.0;
/// Kotak laci dan ikon tunggal.
const TILE_SIZE: f32 = 32.0;

impl Theme {
    pub fn new(dpi: u32, light: bool) -> Self {
        Self { dpi, light, fonts: RefCell::default(), dc: unsafe { CreateCompatibleDC(None) }, turn: 0.0, zoom: Cell::new(1.0) }
    }

    pub fn matches(&self, dpi: u32, light: bool) -> bool {
        self.dpi == dpi && self.light == light
    }

    /// Dari ukuran pada skala 100% ke piksel layar.
    pub fn px(&self, value: f32) -> f32 {
        value * self.dpi as f32 / 96.0 * self.zoom.get()
    }

    fn zoomed<R>(&self, zoom: f32, work: impl FnOnce() -> R) -> R {
        let before = self.zoom.replace(zoom);
        let result = work();
        self.zoom.set(before);
        result
    }

    pub fn whole_px(&self, value: i32) -> i32 {
        self.px(value as f32).round() as i32
    }

    pub fn is_light(&self) -> bool {
        self.light
    }

    pub fn font(&self, face: Face, size: f32) -> HFONT {
        let height = (self.px(size) * OVERSAMPLE as f32).round() as i32;
        *self.fonts.borrow_mut().entry((face, height)).or_insert_with(|| unsafe {
            let name = match face {
                // Kalau tidak ada (Windows 10), GDI memakai Segoe UI biasa.
                Face::Text => w!("Segoe UI Variable Text"),
                Face::Strong => w!("Segoe UI Variable Text Semibold"),
                Face::Icon => w!("Segoe Fluent Icons"),
            };
            let (charset, quality) = (DEFAULT_CHARSET.0.into(), ANTIALIASED_QUALITY.0.into());
            CreateFontW(-height, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, charset, 0, 0, quality, 0, name)
        })
    }

    /// Warna teks taskbar dengan transparansi tertentu.
    pub fn ink(&self, alpha: u32) -> u32 {
        alpha << 24 | if self.light { 0x1A1A1A } else { 0xFFFFFF }
    }

    fn load_color(&self, look: &Look, heat: f32) -> u32 {
        match look.rgb() {
            Some(rgb) => 0xFF00_0000 | rgb,
            None if heat >= 0.9 => 0xFFFF5F57,
            None if heat >= 0.7 => 0xFFFCA03D,
            None => self.accent(),
        }
    }

    pub fn accent(&self) -> u32 {
        if self.light { 0xFF0067C0 } else { 0xFF4CC2FF }
    }

    /// Tinggi teks setelah dilipat selebar `width` piksel.
    pub fn paragraph_height(&self, face: Face, size: f32, text: &str, width: f32) -> f32 {
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut area = RECT { right: (width * OVERSAMPLE as f32) as i32, ..Default::default() };
        unsafe {
            let previous = SelectObject(self.dc, self.font(face, size));
            DrawTextW(self.dc, &mut wide, &mut area, DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX);
            SelectObject(self.dc, previous);
        }
        area.bottom as f32 / OVERSAMPLE as f32
    }

    pub fn measure(&self, face: Face, size: f32, text: &str) -> f32 {
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut extent = SIZE::default();
        unsafe {
            let previous = SelectObject(self.dc, self.font(face, size));
            let _ = GetTextExtentPoint32W(self.dc, &wide, &mut extent);
            SelectObject(self.dc, previous);
        }
        extent.cx as f32 / OVERSAMPLE as f32
    }

    fn two_line_width(&self, top: &str, bottom: &str) -> f32 {
        self.measure(Face::Strong, 12.0, top).max(self.measure(Face::Text, 11.0, bottom)) + 1.0
    }

    fn element_width(&self, element: &Element) -> i32 {
        let width = match element {
            Element::Gauge { label, widest, tile: true, .. } => {
                self.px(8.0) + self.measure(Face::Text, 10.0, label).max(self.measure(Face::Strong, 12.0, widest))
            }
            Element::Gauge { label, widest, look, .. } => self.gauge_width(label, widest, look),
            Element::Text { title, subtitle, max_width, .. } => {
                self.px(2.0 * PAD) + self.two_line_width(title, subtitle).min(self.px(*max_width as f32))
            }
            Element::Song { cover: Some(_), card: false, progress: None, .. } => self.px(COVER_SIZE + 8.0),
            Element::Song { cover, .. } => self.px(if cover.is_some() { 6.0 + COVER_SIZE + 3.0 } else { 4.0 }),
            Element::Button { .. } => self.px(26.0),
            Element::Timer(timer) => self.timer_width(timer),
            Element::Icon { badge, .. } => self.px(if badge.is_empty() { 28.0 } else { 36.0 }),
            Element::Folder { .. } => self.px(TILE_SIZE + 8.0),
            Element::Weather { top, .. } if top.is_empty() => self.px(28.0 + 8.0),
            Element::Weather { top, bottom, .. } => {
                self.px(2.0 * PAD + 28.0 + 8.0) + self.two_line_width(top, bottom)
            }
            Element::Info { glyph, top, bottom, widest, .. } => {
                let icon = if glyph.is_some() { ICON_COLUMN } else { 0.0 };
                self.px(2.0 * PAD + icon) + self.two_line_width(top, bottom).max(self.measure(Face::Strong, 12.0, widest) + 1.0)
            }
            Element::Fan { label, value, widest, look, .. } => {
                if value.is_empty() {
                    return self.px(FAN_SIZE + 6.0).ceil() as i32;
                }
                let mut text = self.measure(Face::Strong, value_size(look), widest).max(self.measure(Face::Strong, value_size(look), value));
                if look.label {
                    text = text.max(self.measure(Face::Text, 11.0, label));
                }
                self.px(FAN_SIZE + 5.0 + 2.0 * fan_pad(look)) + text
            }
        };
        width.ceil() as i32
    }

    pub fn widths(&self, elements: &[Element], zoom: f32) -> Widths {
        self.zoomed(zoom, || {
            let mut total = Widths::default();
            for element in elements {
                let ideal = self.element_width(element);
                let is_text = matches!(element, Element::Text { .. });
                total.ideal += ideal;
                total.readable += if is_text { ideal.min(self.px(SHORTEST_TEXT).round() as i32) } else { ideal };
            }
            total
        })
    }

    /// Menggambar semua elemen di kanvas kosong selebar `width`. `hover` adalah aksi yang
    /// sedang ditunjuk mouse.
    pub fn paint(
        &self,
        canvas: &mut Canvas,
        elements: &[Element],
        (width, height): (i32, i32),
        zoom: f32,
        hover: Option<u32>,
    ) -> Option<Vec<Hit>> {
        canvas.reset(width, height)?;
        let hits = self.draw_row(canvas, elements, Area::new(0.0, 0.0, width as f32, height as f32), zoom, hover);
        canvas.make_clickable();
        Some(hits)
    }

    /// Menggambar elemen berurutan di dalam `row`. Kalau lebarnya berbeda dari lebar ideal,
    /// teks yang menyesuaikan.
    pub fn draw_row(&self, canvas: &mut Canvas, elements: &[Element], row: Area, zoom: f32, hover: Option<u32>) -> Vec<Hit> {
        let mut excess = self.widths(elements, zoom).ideal - row.w as i32;
        let margin = self.px(4.0);
        let whole = Area { y: row.y + margin, h: row.h - 2.0 * margin, ..row };
        self.zoomed(zoom, || {
            let mut hits: Vec<Hit> = Vec::with_capacity(elements.len());
            let mut x = row.x as i32;
            for element in elements {
                let mut span = self.element_width(element);
                if matches!(element, Element::Text { .. }) {
                    let cut = excess.min(span);
                    excess -= cut;
                    span -= cut;
                }
                hits.push(Hit { left: x, right: x + span, action: element.action() });
                x += span;
            }
            if let Some(Element::Song { cover, progress, card, .. }) = elements.first() {
                self.draw_song(canvas, whole, cover, *progress, *card);
            }
            // Bagian yang aksinya sama disorot sebagai satu tombol.
            let mut lit = hits.iter().filter(|h| Some(h.action) == hover);
            if let (Some(first), false) = (lit.next(), matches!(elements.first(), Some(Element::Timer(_)))) {
                let right = lit.next_back().unwrap_or(first).right;
                let area = Area { x: first.left as f32, w: (right - first.left) as f32, ..whole };
                canvas.fill(area, self.px(5.0), if self.light { 0x14000000 } else { 0x1CFFFFFF });
            }
            for (element, hit) in elements.iter().zip(&hits) {
                let area = Area { x: hit.left as f32, w: (hit.right - hit.left) as f32, ..whole };
                self.draw(canvas, element, area, hover == Some(hit.action));
            }
            hits
        })
    }

    fn draw(&self, canvas: &mut Canvas, element: &Element, a: Area, hover: bool) {
        let middle = a.y + a.h / 2.0;
        match element {
            Element::Gauge { label, value, level, heat, look, tile: true, .. } => {
                self.draw_tile(canvas, a, (label, value), *level, self.load_color(look, *heat));
            }
            Element::Gauge { label, value, level, heat, history, look, .. } => {
                self.draw_gauge(canvas, a, label, value, (*level, *heat), history, look);
            }
            Element::Text { title, subtitle, .. } => {
                let inner = Area::new(a.x + self.px(PAD), a.y, a.w - self.px(2.0 * PAD), a.h);
                self.two_lines(canvas, inner, title, subtitle);
            }
            // Sisanya sudah digambar oleh `draw_song`, karena latarnya mencakup seluruh modul.
            Element::Song { cover, playing, card, progress, .. } => {
                let alone = cover.is_some() && !card && progress.is_none();
                if alone && !playing {
                    // Tanpa tombol, hanya ini yang menandakan lagunya sedang dijeda.
                    let square = self.cover_square(a);
                    canvas.fill(square, self.px(4.0), 0x90000000);
                    canvas.text(self.font(Face::Icon, 13.0), "\u{E769}", square, 0xFFFFFFFF, DT_CENTER);
                }
            }
            Element::Button { glyph, .. } => {
                let font = self.font(Face::Icon, 12.0);
                canvas.text(font, &glyph.to_string(), a, self.ink(0xFF), DT_CENTER);
            }
            Element::Timer(timer) => self.draw_timer(canvas, timer, a, hover),
            Element::Icon { glyph, badge, .. } => {
                let icon = Area { w: self.px(28.0), ..a };
                canvas.text(self.font(Face::Icon, 17.0), &glyph.to_string(), icon, self.ink(0xE8), DT_CENTER);
                if !badge.is_empty() {
                    let radius = self.px(7.5);
                    let width = (self.measure(Face::Strong, 10.0, badge) + self.px(7.0)).max(2.0 * radius);
                    let spot = Area::new(a.x + a.w - width - self.px(3.0), middle - self.px(15.0), width, 2.0 * radius);
                    canvas.fill(spot, radius, self.accent());
                    let ink = if self.light { 0xFFFFFFFF } else { 0xFF10222E };
                    canvas.text(self.font(Face::Strong, 10.0), badge, spot, ink, DT_CENTER);
                }
            }
            Element::Folder { glyphs, .. } => self.draw_folder(canvas, a, glyphs),
            Element::Weather { sky, night, top, bottom, .. } => {
                let size = self.px(28.0);
                let icon = Area::new(a.x + self.px(PAD), middle - size / 2.0, size, size);
                if top.is_empty() {
                    let icon = Area { x: a.x + (a.w - size) / 2.0, ..icon };
                    sky::draw(canvas, icon, *sky, *night);
                    return;
                }
                sky::draw(canvas, icon, *sky, *night);
                let left = icon.x + size + self.px(8.0);
                let text = Area::new(left, a.y, a.x + a.w - left - self.px(PAD) + 1.0, a.h);
                self.two_lines(canvas, text, top, bottom);
            }
            Element::Info { glyph, top, bottom, .. } => {
                let mut left = a.x + self.px(PAD);
                if let Some(glyph) = glyph {
                    let icon = Area::new(left, a.y, self.px(18.0), a.h);
                    canvas.text(self.font(Face::Icon, 16.0), &glyph.to_string(), icon, self.accent(), DT_CENTER);
                    left += self.px(ICON_COLUMN);
                }
                let text = Area::new(left, a.y, a.x + a.w - left - self.px(PAD) + 1.0, a.h);
                self.two_lines(canvas, text, top, bottom);
            }
            Element::Fan { label, value, look, .. } => {
                self.draw_card(canvas, a, look);
                let radius = self.px(if value.is_empty() { FAN_SIZE / 2.0 + 1.0 } else { FAN_SIZE / 2.0 });
                let left = if value.is_empty() { a.x + a.w / 2.0 - radius } else { a.x + self.px(fan_pad(look)) };
                let color = look.rgb().map_or(self.accent(), |rgb| 0xFF00_0000 | rgb);
                canvas.fan((left + radius, middle), radius, self.turn, color, self.ink(0x40));
                self.draw_reading(canvas, a, left + 2.0 * radius + self.px(5.0), label, value, look);
            }
        }
    }

    fn draw_song(&self, canvas: &mut Canvas, a: Area, cover: &Option<Option<Arc<Cover>>>, progress: Option<f32>, card: bool) {
        let radius = self.px(7.0);
        if card {
            let body = Area { x: a.x + 1.0, w: a.w - 2.0, ..a };
            canvas.fill(body, radius, if self.light { 0xB4FFFFFF } else { 0x96101012 });
        }
        let mut left = a.x + self.px(8.0);
        if let Some(cover) = cover {
            let alone = !card && progress.is_none();
            let square = if alone { self.cover_square(a) } else { self.cover_square(Area { x: a.x + self.px(2.0), ..a }) };
            let size = square.w;
            match cover {
                Some(cover) => canvas.picture(square, self.px(4.0), &cover.small),
                None => {
                    canvas.fill(square, self.px(4.0), BRAND);
                    canvas.text(self.font(Face::Icon, 15.0), "\u{EC4F}", square, 0xFFFFFFFF, DT_CENTER);
                }
            }
            left = square.x + size + self.px(3.0 + PAD);
        }
        if let Some(progress) = progress {
            let height = self.px(2.0);
            let line = Area::new(left, a.y + a.h - height - 1.0, a.x + a.w - left - radius, height);
            canvas.fill(line, height, self.ink(0x28));
            canvas.fill(Area { w: line.w * progress.clamp(0.0, 1.0), ..line }, height, 0xFF2F80FF);
        }
    }

    fn cover_square(&self, a: Area) -> Area {
        let size = self.px(COVER_SIZE).round();
        Area::new((a.x + self.px(4.0)).round(), (a.y + (a.h - size) / 2.0).round(), size, size)
    }

    /// Label, angka, dan garis tipis sebagai pengganti bentuk indikator yang lebih lebar.
    fn draw_tile(&self, canvas: &mut Canvas, a: Area, (label, value): (&str, &str), level: f32, color: u32) {
        let middle = a.y + a.h / 2.0;
        let row = |from: f32, height: f32| Area { y: middle + self.px(from), h: self.px(height), ..a };
        canvas.text(self.font(Face::Text, 10.0), label, row(-17.0, 13.0), self.ink(0xB4), DT_CENTER);
        canvas.text(self.font(Face::Strong, 12.0), value, row(-5.0, 16.0), self.ink(0xFF), DT_CENTER);
        let line = Area::new(a.x + self.px(4.0), middle + self.px(12.5), a.w - self.px(8.0), self.px(2.5));
        canvas.fill(line, line.h, self.ink(0x30));
        canvas.fill(Area { w: line.w * level.clamp(0.0, 1.0), ..line }, line.h, color);
    }

    /// Kotak berisi sampai empat ikon, seperti folder aplikasi di ponsel.
    fn draw_folder(&self, canvas: &mut Canvas, a: Area, glyphs: &[char]) {
        let size = self.px(TILE_SIZE);
        let tile = Area::new(a.x + self.px(4.0), a.y + (a.h - size) / 2.0, size, size);
        canvas.fill(tile, self.px(8.0), self.ink(0x1E));
        if glyphs.is_empty() {
            canvas.text(self.font(Face::Icon, 15.0), "\u{E8B7}", tile, self.ink(0xD0), DT_CENTER);
            return;
        }
        let half = size / 2.0 - self.px(3.0);
        let grid = self.px(3.0);
        for (glyph, k) in glyphs.iter().take(4).zip(0..) {
            let cell = match glyphs.len() {
                1 => tile,
                2 => Area::new(tile.x + grid + half as f32, tile.y, half, size),
                _ => Area::new(tile.x + grid + half * (k % 2) as f32, tile.y + grid + half * (k / 2) as f32, half, half),
            };
            let font = self.font(Face::Icon, if glyphs.len() == 1 { 16.0 } else { 10.5 });
            canvas.text(font, &glyph.to_string(), cell, self.ink(0xE8), DT_CENTER);
        }
    }

    fn draw_card(&self, canvas: &mut Canvas, a: Area, look: &Look) {
        if look.card {
            canvas.fill(Area { x: a.x + 1.0, w: a.w - 2.0, ..a }, self.px(6.0), self.ink(0x16));
        }
    }

    /// Label di atas nilai, atau nilai saja yang lebih besar.
    fn draw_reading(&self, canvas: &mut Canvas, a: Area, left: f32, label: &str, value: &str, look: &Look) {
        let value_font = self.font(Face::Strong, value_size(look));
        let column = Area::new(left, a.y, a.x + a.w - left, a.h);
        if look.label {
            let (middle, line) = (a.y + a.h / 2.0, self.px(15.5));
            let small = self.font(Face::Text, 11.0);
            canvas.text(small, label, Area { y: middle - line, h: line, ..column }, self.ink(0xB4), DT_LEFT);
            canvas.text(value_font, value, Area { y: middle, h: line, ..column }, self.ink(0xFF), DT_LEFT);
        } else {
            canvas.text(value_font, value, column, self.ink(0xFF), DT_LEFT);
        }
    }

    fn two_lines(&self, canvas: &mut Canvas, a: Area, top: &str, bottom: &str) {
        let (strong, small) = (self.font(Face::Strong, 12.0), self.font(Face::Text, 11.0));
        if bottom.is_empty() {
            canvas.text(strong, top, a, self.ink(0xFF), DT_END_ELLIPSIS);
            return;
        }
        let (middle, line) = (a.y + a.h / 2.0, self.px(16.0));
        canvas.text(strong, top, Area { y: middle - line, h: line, ..a }, self.ink(0xFF), DT_END_ELLIPSIS);
        canvas.text(small, bottom, Area { y: middle, h: line, ..a }, self.ink(0xB4), DT_END_ELLIPSIS);
    }

    fn gauge_width(&self, label: &str, widest: &str, look: &Look) -> f32 {
        let label_width = if look.label { self.measure(Face::Text, 11.0, label) } else { 0.0 };
        let text = label_width.max(self.measure(Face::Strong, value_size(look), widest));
        let body = match look.shape {
            Shape::Bar => self.px(9.0) + text,
            Shape::Ring if look.label => self.px(30.0 + 6.0) + label_width,
            Shape::Ring => self.px(30.0),
            Shape::Line => {
                let gap = if look.label { self.px(6.0) } else { 0.0 };
                (label_width + gap + self.measure(Face::Strong, 12.0, widest)).max(self.px(40.0))
            }
            Shape::Graph => self.px(50.0) + text,
            Shape::Text => text,
        };
        body + self.px(2.0 * gauge_pad(look))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_gauge(
        &self,
        canvas: &mut Canvas,
        a: Area,
        label: &str,
        value: &str,
        (level, heat): (f32, f32),
        history: &[f32],
        look: &Look,
    ) {
        self.draw_card(canvas, a, look);
        let level = level.clamp(0.0, 1.0);
        let color = self.load_color(look, heat);
        let track = self.ink(0x30);
        let middle = a.y + a.h / 2.0;
        let pad = self.px(gauge_pad(look));
        let (left, right) = (a.x + pad, a.x + a.w - pad);
        let small = self.font(Face::Text, 11.0);
        let stacked = |canvas: &mut Canvas, left: f32| self.draw_reading(canvas, a, left, label, value, look);

        match look.shape {
            Shape::Bar => {
                let (width, height) = (self.px(3.0), self.px(26.0));
                let bar = Area::new(left, middle - height / 2.0, width, height);
                canvas.fill(bar, width / 2.0, track);
                let filled = height * level;
                canvas.fill(Area { y: bar.y + height - filled, h: filled, ..bar }, width / 2.0, color);
                stacked(canvas, left + self.px(9.0));
            }
            Shape::Ring => {
                let radius = self.px(15.0);
                let centre = (left + radius, middle);
                canvas.ring(centre, radius, self.px(3.0), 1.0, track);
                canvas.ring(centre, radius, self.px(3.0), level, color);
                let number = value.trim_end_matches(['%', 'C', '°']);
                let inside = Area::circle(centre.0, centre.1, radius);
                canvas.text(self.font(Face::Strong, 10.0), number, inside, self.ink(0xFF), DT_CENTER);
                if look.label {
                    let x = left + 2.0 * radius + self.px(6.0);
                    canvas.text(small, label, Area::new(x, a.y, a.x + a.w - x, a.h), self.ink(0xB4), DT_LEFT);
                }
            }
            Shape::Line => {
                let row = Area::new(left, middle - self.px(14.0), right - left, self.px(17.0));
                if look.label {
                    canvas.text(small, label, row, self.ink(0xB4), DT_LEFT);
                }
                canvas.text(self.font(Face::Strong, 12.0), value, row, self.ink(0xFF), DT_RIGHT);
                let thickness = self.px(4.0);
                let line = Area::new(left, middle + self.px(6.0), right - left, thickness);
                canvas.fill(line, thickness / 2.0, track);
                canvas.fill(Area { w: line.w * level, ..line }, thickness / 2.0, color);
            }
            Shape::Graph => {
                let (width, height) = (self.px(44.0), self.px(28.0));
                let frame = Area::new(left, middle - height / 2.0, width, height);
                canvas.fill(frame, self.px(3.0), self.ink(0x18));
                let step = width / HISTORY as f32;
                for (age, sample) in history.iter().rev().take(HISTORY).enumerate() {
                    let tall = (height * sample.clamp(0.0, 1.0)).max(1.0);
                    let x = frame.x + width - step * (age + 1) as f32;
                    let column = Area::new(x, frame.y + height - tall, step, tall);
                    canvas.fill(column, 0.0, color & 0x00FF_FFFF | 0xB000_0000);
                }
                stacked(canvas, left + self.px(50.0));
            }
            Shape::Text => stacked(canvas, left),
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            for font in self.fonts.borrow().values() {
                let _ = DeleteObject(*font);
            }
        }
    }
}

/// Jumlah sampel yang muat di grafik.
pub const HISTORY: usize = 22;

fn value_size(look: &Look) -> f32 {
    if look.label { 12.0 } else { 15.0 }
}

fn gauge_pad(look: &Look) -> f32 {
    if look.card { 9.0 } else { PAD }
}

fn fan_pad(look: &Look) -> f32 {
    if look.card { 7.0 } else { 3.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> Vec<Element> {
        let title = "Judul lagu yang sangat panjang sekali".to_string();
        vec![
            Element::Text { title, subtitle: String::new(), max_width: 150, action: 0 },
            Element::Button { glyph: 'x', action: 1 },
        ]
    }

    #[test]
    fn text_takes_up_the_difference_in_width() {
        let (theme, mut canvas) = (Theme::new(96, false), Canvas::new(8, 8).unwrap());
        assert_eq!(theme.widths(&song(), 1.0), Widths { ideal: 162 + 26, readable: 60 + 26 });
        for width in [86, 188, 300] {
            let hits = theme.paint(&mut canvas, &song(), (width, 48), 1.0, Some(1)).unwrap();
            assert_eq!(hits.iter().map(|h| (h.left, h.right)).collect::<Vec<_>>(), [(0, width - 26), (width - 26, width)]);
        }
    }

    #[test]
    fn zoom_scales_the_width_and_does_not_leak() {
        let theme = Theme::new(96, false);
        let normal = theme.widths(&song(), 1.0).ideal;
        let large = theme.widths(&song(), 1.25).ideal;
        assert!((large as f32 / normal as f32 - 1.25).abs() < 0.03);
        assert_eq!(theme.px(10.0), 10.0);
    }

    #[test]
    fn every_gauge_shape_has_room_for_its_text() {
        let theme = Theme::new(144, false);
        for shape in [Shape::Bar, Shape::Ring, Shape::Line, Shape::Graph, Shape::Text] {
            for label in [true, false] {
                let look = Look::new(shape, "auto", label, false);
                let width = theme.gauge_width("CPU", "100%", &look);
                let text = if shape == Shape::Ring { 0.0 } else { theme.measure(Face::Strong, value_size(&look), "100%") };
                assert!(width >= text + theme.px(2.0 * PAD) - 1.0 || shape == Shape::Line, "{look:?}");
                assert!(width < theme.px(150.0), "{look:?}");
            }
        }
    }
}
