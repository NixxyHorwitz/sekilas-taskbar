//! Mengukur dan menggambar elemen modul.

use crate::canvas::{Area, Canvas, OVERSAMPLE};
use crate::config::{Look, Shape};
use crate::marks::SAMPLES;
use crate::modules::{Cell, Element, NOTHING, Sky};
use crate::sky;
use crate::cover::Cover;
use crate::touch::{Feel, Touched};
use std::cell::{Cell as StdCell, RefCell};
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
    /// Irama batang lagu, dalam radian.
    pub beat: f32,
    /// Kartu jam lipat yang sedang berganti di modul yang digambar.
    pub fold: Option<Fold>,
    /// Tombol yang sedang bergerak di modul yang digambar.
    pub touch: StdCell<Option<Touched>>,
    /// Ikon bergerak yang ditahan, untuk digambar sendiri tanpa mengulang isi modul lainnya.
    /// `None` berarti digambar seperti biasa.
    pub held: StdCell<Option<Icon>>,
    /// Detik animasi cuaca.
    pub clock: f32,
    /// Warna tulisan dan latar pilihan pengguna untuk modul yang digambar, 0xRRGGBB.
    pub coat: StdCell<(Option<u32>, Option<u32>)>,
    /// Ukuran modul yang sedang digambar, terhadap ukuran normalnya.
    zoom: StdCell<f32>,
}

/// Letak dan isi ikon yang bergerak. Lebarnya nol sampai modulnya digambar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Icon {
    pub a: Area,
    pub art: Art,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Art {
    Sky { sky: Sky, night: bool },
    Fan { blades: u32, rim: u32 },
}

impl Default for Icon {
    fn default() -> Self {
        Self { a: Area::new(0.0, 0.0, 0.0, 0.0), art: Art::Sky { sky: Sky::Unknown, night: false } }
    }
}

/// Kartu jam lipat di tengah animasinya.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    pub old: Vec<String>,
    /// 0.0 baru mulai, 1.0 selesai.
    pub progress: f32,
}

/// Lebar ideal, dan lebar terkecil yang teksnya masih terbaca.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Widths {
    pub ideal: i32,
    pub readable: i32,
    /// Lebar yang masih berguna kalau ada ruang sisa.
    pub most: i32,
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
/// Judul boleh melebar sampai sekian kali batas pilihan pengguna selama ruangnya kosong.
const STRETCH: f32 = 1.8;

/// Hijau, lalu jingga, lalu merah di puncaknya, kecuali warnanya dipilih sendiri.
fn lamp_color(look: &Look, k: usize, lamps: usize) -> u32 {
    match look.rgb() {
        Some(rgb) => 0xFF00_0000 | rgb,
        None if k + 1 == lamps => 0xFFFF5F57,
        None if k * 7 >= lamps * 4 => 0xFFFCA03D,
        None => 0xFF52C77A,
    }
}

impl Theme {
    pub fn new(dpi: u32, light: bool) -> Self {
        Self { dpi, light, fonts: RefCell::default(), dc: unsafe { CreateCompatibleDC(None) }, turn: 0.0, beat: 0.0, held: StdCell::default(), clock: 0.0, coat: StdCell::default(), fold: None, touch: StdCell::default(), zoom: StdCell::new(1.0) }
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
        alpha << 24 | self.coat.get().0.unwrap_or(if self.light { 0x1A1A1A } else { 0xFFFFFF })
    }

    fn load_color(&self, look: &Look, heat: f32) -> u32 {
        look.rgb().map_or_else(|| self.heat_color(heat), |rgb| 0xFF00_0000 | rgb)
    }

    /// Biru selama aman, lalu oranye dan merah.
    pub fn heat_color(&self, heat: f32) -> u32 {
        match heat {
            heat if heat >= 0.9 => 0xFFFF5F57,
            heat if heat >= 0.7 => 0xFFFCA03D,
            _ => self.accent(),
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

    /// Membagi baris yang tidak muat di `width` menjadi dua, tanpa memotong kata.
    fn fold_line<'t>(&self, line: &'t str, width: f32) -> Option<(&'t str, &'t str)> {
        if self.measure(Face::Strong, 12.0, line) <= width {
            return None;
        }
        let fits = |at: &usize| self.measure(Face::Strong, 11.5, &line[..*at]) <= width;
        let at = line.match_indices(' ').map(|(at, _)| at).take_while(fits).last()?;
        Some((&line[..at], line[at..].trim_start()))
    }

    fn two_line_width(&self, top: &str, bottom: &str) -> f32 {
        self.measure(Face::Strong, 12.0, top).max(self.measure(Face::Text, 11.0, bottom)) + 1.0
    }

    fn column_width(&self, cells: &[Cell]) -> f32 {
        let label = cells.iter().map(|c| self.measure(Face::Text, 11.0, &c.label)).fold(0.0, f32::max);
        let value = cells.iter().map(|c| self.measure(Face::Strong, 11.5, c.widest).max(self.measure(Face::Strong, 11.5, &c.value)));
        label + self.px(5.0) + value.fold(0.0, f32::max) + 1.0
    }

    fn element_width(&self, element: &Element) -> i32 {
        let width = match element {
            Element::Gauge { look, tile: true, .. } if matches!(look.shape, Shape::Ring | Shape::Arc) => self.px(2.0 * TILE_RING + 8.0),
            Element::Gauge { label, widest, tile: true, .. } => {
                self.px(8.0) + self.measure(Face::Text, 10.0, label).max(self.measure(Face::Strong, 12.0, widest))
            }
            Element::Gauge { label, widest, look, .. } => self.gauge_width(label, widest, look),
            Element::Text { title, subtitle, max_width, .. } => {
                self.px(2.0 * PAD) + self.two_line_width(title, subtitle).min(self.px(*max_width as f32))
            }
            // Lebarnya tetap, supaya modul lain tidak bergeser tiap ganti baris.
            Element::Lyric { max_width, .. } => self.px(2.0 * PAD + *max_width as f32),
            Element::Song { cover: Some(_), card: false, progress: None, .. } => self.px(COVER_SIZE + 8.0),
            Element::Song { cover, .. } => self.px(if cover.is_some() { 6.0 + COVER_SIZE + 3.0 } else { 4.0 }),
            Element::Button { .. } => self.px(26.0),
            Element::Timer(timer) => self.timer_width(timer),
            Element::Icon { .. } => self.px(28.0),
            Element::Mark { mark, .. } => self.mark_width(mark),
            Element::Big { text, widest, .. } => {
                self.px(2.0 * PAD) + self.measure(Face::Strong, BIG, text).max(self.measure(Face::Strong, BIG, widest)) + 1.0
            }
            Element::Table { cells, .. } => {
                let columns: f32 = cells.chunks(2).map(|c| self.column_width(c)).sum();
                columns + self.px(2.0 * PAD) + self.px(COLUMN_GAP) * (cells.len().div_ceil(2) as f32 - 1.0).max(0.0)
            }
            Element::Back { .. } => 0.0,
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

    /// Menahan ikon yang akan digambar sendiri oleh [`Self::draw_icon`].
    fn hold(&self, a: Area, art: Art) -> bool {
        let holds = self.held.get().is_some();
        if holds {
            self.held.set(Some(Icon { a, art }));
        }
        holds
    }

    /// Menggambar ikon bergerak pada saat ini.
    pub fn draw_icon(&self, canvas: &mut Canvas, icon: &Icon) {
        match icon.art {
            Art::Sky { sky, night } => sky::draw(canvas, icon.a, sky, night, Some(self.clock)),
            Art::Fan { blades, rim } => {
                let radius = icon.a.w / 2.0;
                canvas.fan((icon.a.x + radius, icon.a.y + radius), radius, self.turn, blades, rim);
            }
        }
    }

    pub fn widths(&self, elements: &[Element], zoom: f32) -> Widths {
        self.zoomed(zoom, || {
            let mut total = Widths::default();
            for element in elements {
                let ideal = self.element_width(element);
                let is_text = element.stretches();
                total.ideal += ideal;
                total.readable += if is_text { ideal.min(self.px(SHORTEST_TEXT).round() as i32) } else { ideal };
                total.most += match element {
                    Element::Text { title, subtitle, max_width, .. } => {
                        let whole = self.two_line_width(title, subtitle).min(self.px(*max_width as f32 * STRETCH));
                        (whole + self.px(2.0 * PAD)).ceil() as i32
                    }
                    Element::Lyric { max_width, .. } => self.px(*max_width as f32 * STRETCH + 2.0 * PAD).ceil() as i32,
                    _ => ideal,
                };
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
                if element.stretches() {
                    let cut = excess.min(span);
                    excess -= cut;
                    span -= cut;
                }
                hits.push(Hit { left: x, right: x + span, action: element.action() });
                x += span;
            }
            let back = self.coat.get().1;
            if let (Some(rgb), false) = (back, elements.is_empty()) {
                let body = Area { x: whole.x + 1.0, w: whole.w - 2.0, ..whole };
                canvas.fill(body, self.px(7.0), 0xEB00_0000 | rgb);
            }
            if let Some(Element::Song { cover, progress, card, .. }) = elements.first() {
                self.draw_song(canvas, whole, cover, *progress, *card, back.is_some());
            }
            // Bagian yang aksinya sama disorot sebagai satu tombol.
            if let (Some(Element::Back { tint }), None) = (elements.first(), back) {
                let body = Area { x: whole.x + 1.0, w: whole.w - 2.0, ..whole };
                let neutral = if self.light { 0xB4FFFFFF } else { 0x96101012 };
                canvas.gradient(body, self.px(7.0), tint.unwrap_or((neutral, neutral)), (body.y, body.y + body.h));
            }
            if hover == Some(TARGET) {
                let body = Area { x: whole.x + 1.0, w: whole.w - 2.0, ..whole };
                canvas.fill(body, self.px(7.0), 0x662F6BFF);
            }
            let feel = |action: u32| match self.touch.get() {
                Some(touched) if touched.action == action => touched.feel,
                _ if hover == Some(action) => Feel::LIT,
                _ => Feel::default(),
            };
            let key = hover.is_some_and(|action| Element::is_key(elements, action));
            let mut lit = hits.iter().filter(|h| Some(h.action) == hover && h.action != NOTHING);
            if let (Some(first), false) = (lit.next(), key || matches!(elements.first(), Some(Element::Timer(_)))) {
                let right = lit.next_back().unwrap_or(first).right;
                let area = Area { x: first.left as f32, w: (right - first.left) as f32, ..whole };
                canvas.fill(area, self.px(5.0), if self.light { 0x14000000 } else { 0x1CFFFFFF });
            }
            for (element, hit) in elements.iter().zip(&hits) {
                let area = Area { x: hit.left as f32, w: (hit.right - hit.left) as f32, ..whole };
                if Element::is_key(elements, hit.action) {
                    self.draw_key(canvas, element, area, feel(hit.action));
                } else {
                    self.draw(canvas, element, area, hover == Some(hit.action));
                }
            }
            hits
        })
    }

    fn draw(&self, canvas: &mut Canvas, element: &Element, a: Area, hover: bool) {
        let middle = a.y + a.h / 2.0;
        match element {
            Element::Gauge { label, value, level, heat, look, tile: true, .. } => {
                self.draw_tile(canvas, a, (label, value), *level, self.load_color(look, *heat), look);
            }
            Element::Gauge { label, value, level, heat, history, look, .. } => {
                self.draw_gauge(canvas, a, label, value, (*level, *heat), history, look);
            }
            Element::Text { title, subtitle, .. } => {
                let inner = Area::new(a.x + self.px(PAD), a.y, a.w - self.px(2.0 * PAD), a.h);
                self.two_lines(canvas, inner, title, subtitle);
            }
            Element::Lyric { line, below, .. } => {
                let inner = Area::new(a.x + self.px(PAD), a.y, a.w - self.px(2.0 * PAD), a.h);
                match self.fold_line(line, inner.w) {
                    Some((top, bottom)) => {
                        let (font, height) = (self.font(Face::Strong, 11.5), self.px(16.0));
                        for (text, y) in [(top, middle - height), (bottom, middle)] {
                            canvas.text(font, text, Area { y, h: height, ..inner }, self.ink(0xFF), DT_END_ELLIPSIS);
                        }
                    }
                    None => self.two_lines(canvas, inner, line, below),
                }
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
            Element::Button { glyph, on, .. } => {
                let font = self.font(Face::Icon, 12.0);
                canvas.text(font, &glyph.to_string(), a, self.ink(if *on { 0xFF } else { 0x50 }), DT_CENTER);
            }
            Element::Mark { mark, .. } => self.draw_mark(canvas, a, mark, hover),
            Element::Big { text, .. } => {
                canvas.text(self.font(Face::Strong, BIG), text, a, self.ink(0xFF), DT_CENTER);
            }
            Element::Table { cells, .. } => self.draw_table(canvas, a, cells),
            Element::Back { .. } => {}
            Element::Timer(timer) => self.draw_timer(canvas, timer, a, hover),
            Element::Icon { glyph, .. } => {
                canvas.text(self.font(Face::Icon, 17.0), &glyph.to_string(), a, self.ink(0xE8), DT_CENTER);
            }
            Element::Folder { glyphs, .. } => self.draw_folder(canvas, a, glyphs),
            Element::Weather { sky, night, moves, top, bottom, .. } => {
                let time = moves.then_some(self.clock);
                let size = self.px(28.0);
                let icon = Area::new(a.x + self.px(PAD), middle - size / 2.0, size, size);
                let icon = if top.is_empty() { Area { x: a.x + (a.w - size) / 2.0, ..icon } } else { icon };
                if !self.hold(icon, Art::Sky { sky: *sky, night: *night }) {
                    sky::draw(canvas, icon, *sky, *night, time);
                }
                if top.is_empty() {
                    return;
                }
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
                let icon = Area::new(left, middle - radius, 2.0 * radius, 2.0 * radius);
                let (blades, rim) = (color, self.ink(0x40));
                if !self.hold(icon, Art::Fan { blades, rim }) {
                    canvas.fan((left + radius, middle), radius, self.turn, blades, rim);
                }
                self.draw_reading(canvas, a, left + 2.0 * radius + self.px(5.0), label, value, look);
            }
        }
    }

    /// Tombol ikon, lengkap dengan lingkaran yang muncul di belakangnya.
    fn draw_key(&self, canvas: &mut Canvas, element: &Element, a: Area, feel: Feel) {
        let (glyph, size, rest) = match element {
            Element::Button { glyph, on, .. } => (glyph, 12.0, if *on { 0xDC } else { 0x50 }),
            Element::Icon { glyph, .. } => (glyph, 17.0, 0xE8),
            _ => return,
        };
        let radius = a.w.min(a.h) / 2.0 * feel.scale();
        let disc = Area::circle(a.x + a.w / 2.0, a.y + a.h / 2.0, radius.min(a.w / 2.0));
        if feel.back() > 0 {
            canvas.fill(disc, radius, self.ink(feel.back()));
        }
        canvas.text(self.font(Face::Icon, feel.icon(size)), &glyph.to_string(), a, self.ink(feel.alpha(rest)), DT_CENTER);
    }

    fn draw_song(&self, canvas: &mut Canvas, a: Area, cover: &Option<Option<Arc<Cover>>>, progress: Option<f32>, card: bool, backed: bool) {
        let radius = self.px(7.0);
        if card && !backed {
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
    fn draw_tile(&self, canvas: &mut Canvas, a: Area, (label, value): (&str, &str), level: f32, color: u32, look: &Look) {
        let middle = a.y + a.h / 2.0;
        if matches!(look.shape, Shape::Ring | Shape::Arc) {
            let radius = self.px(TILE_RING);
            let centre = (a.x + a.w / 2.0, middle);
            self.draw_dial(canvas, centre, radius, look.shape, level.clamp(0.0, 1.0), color);
            let row = |from: f32, height: f32| Area { y: middle + self.px(from), h: self.px(height), ..Area::circle(centre.0, middle, radius) };
            canvas.text(self.font(Face::Text, 7.0), label, row(-11.5, 10.0), self.ink(0xC0), DT_CENTER);
            canvas.text(self.font(Face::Strong, 11.0), value, row(-3.5, 14.0), self.ink(0xFF), DT_CENTER);
            return;
        }
        let row = |from: f32, height: f32| Area { y: middle + self.px(from), h: self.px(height), ..a };
        canvas.text(self.font(Face::Text, 10.0), label, row(-17.0, 13.0), self.ink(0xB4), DT_CENTER);
        canvas.text(self.font(Face::Strong, 12.0), value, row(-5.0, 16.0), self.ink(0xFF), DT_CENTER);
        let line = Area::new(a.x + self.px(4.0), middle + self.px(12.5), a.w - self.px(8.0), self.px(2.5));
        match look.shape {
            Shape::Text => {}
            Shape::Segments => {
                const LAMPS: usize = 5;
                let step = (line.w + self.px(1.5)) / LAMPS as f32;
                let lit = (level * LAMPS as f32).ceil() as usize;
                for k in 0..LAMPS {
                    let lamp = Area { x: line.x + step * k as f32, w: step - self.px(1.5), ..line };
                    canvas.fill(lamp, 1.0, if k < lit { lamp_color(look, k, LAMPS) } else { self.ink(0x30) });
                }
            }
            _ => {
                canvas.fill(line, line.h, self.ink(0x30));
                canvas.fill(Area { w: line.w * level.clamp(0.0, 1.0), ..line }, line.h, color);
            }
        }
    }

    /// Cincin penuh, atau busur yang terbuka di bawah seperti speedometer.
    fn draw_dial(&self, canvas: &mut Canvas, centre: (f32, f32), radius: f32, shape: Shape, level: f32, color: u32) {
        const SWEEP: f32 = 0.72;
        let track = self.ink(0x30);
        if shape == Shape::Ring {
            canvas.ring(centre, radius, self.px(3.0), 1.0, track);
            canvas.ring(centre, radius, self.px(3.0), level, color);
        } else {
            let centre = (centre.0, centre.1 + self.px(1.5));
            canvas.arc(centre, radius, self.px(3.5), -SWEEP / 2.0, SWEEP, track);
            canvas.arc(centre, radius, self.px(3.5), -SWEEP / 2.0, SWEEP * level, color);
        }
    }

    fn draw_table(&self, canvas: &mut Canvas, a: Area, cells: &[Cell]) {
        let (label, strong) = (self.font(Face::Text, 11.0), self.font(Face::Strong, 11.5));
        let (middle, line) = (a.y + a.h / 2.0, self.px(16.0));
        let mut x = a.x + self.px(PAD);
        for column in cells.chunks(2) {
            let width = self.column_width(column);
            let top = if column.len() == 1 { middle - line / 2.0 } else { middle - line };
            for (cell, k) in column.iter().zip(0..) {
                let row = Area::new(x, top + line * k as f32, width, line);
                canvas.text(label, &cell.label, row, self.ink(0xA8), DT_LEFT);
                let ink = if cell.heat >= 0.7 { self.heat_color(cell.heat) } else { self.ink(0xFF) };
                canvas.text(strong, &cell.value, row, ink, DT_RIGHT);
            }
            x += width + self.px(COLUMN_GAP);
        }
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
            Shape::Ring | Shape::Arc if look.label => self.px(30.0 + 6.0) + label_width,
            Shape::Ring | Shape::Arc => self.px(30.0),
            Shape::Segments => self.px(15.0) + text,
            Shape::Fill => text.max(self.px(26.0)) + self.px(10.0),
            Shape::Line => {
                let gap = if look.label { self.px(6.0) } else { 0.0 };
                (label_width + gap + self.measure(Face::Strong, 12.0, widest)).max(self.px(40.0))
            }
            Shape::Graph | Shape::Area => self.px(50.0) + text,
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
            Shape::Ring | Shape::Arc => {
                let radius = self.px(15.0);
                let centre = (left + radius, middle);
                self.draw_dial(canvas, centre, radius, look.shape, level, color);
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
            Shape::Area => {
                let (width, height) = (self.px(44.0), self.px(28.0));
                self.curve(canvas, Area::new(left, middle - height / 2.0, width, height), history, SAMPLES, color);
                stacked(canvas, left + self.px(50.0));
            }
            Shape::Segments => {
                const LAMPS: usize = 7;
                let (step, height) = (self.px(4.0), self.px(2.8));
                let lit = (level * LAMPS as f32).ceil() as usize;
                for k in 0..LAMPS {
                    let y = middle + self.px(14.0) - step * (k + 1) as f32 + (step - height) / 2.0;
                    let ink = if k < lit { lamp_color(look, k, LAMPS) } else { track };
                    canvas.fill(Area::new(left, y, self.px(9.0), height), 1.0, ink);
                }
                stacked(canvas, left + self.px(15.0));
            }
            Shape::Fill => {
                let frame = Area::new(left, middle - self.px(16.0), right - left, self.px(32.0));
                canvas.fill(frame, self.px(7.0), self.ink(0x18));
                canvas.fill_from(frame, self.px(7.0), color & 0x00FF_FFFF | 0x8000_0000, frame.y + frame.h * (1.0 - level));
                if look.label {
                    let row = |y: f32| Area { y, h: self.px(14.5), ..frame };
                    canvas.text(self.font(Face::Text, 10.0), label, row(frame.y + self.px(1.5)), self.ink(0xC8), DT_CENTER);
                    canvas.text(self.font(Face::Strong, 12.0), value, row(frame.y + self.px(14.5)), self.ink(0xFF), DT_CENTER);
                } else {
                    canvas.text(self.font(Face::Strong, 13.0), value, frame, self.ink(0xFF), DT_CENTER);
                }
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
/// Jari-jari cincin yang memuat label dan angkanya sekaligus.
const TILE_RING: f32 = 17.0;
/// Pengganti aksi yang ditunjuk mouse: seluruh modul menyala karena akan digabung.
pub const TARGET: u32 = u32::MAX;
/// Huruf untuk nilai yang berdiri sendiri.
const BIG: f32 = 18.0;
/// Jarak antar kolom tabel.
const COLUMN_GAP: f32 = 10.0;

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
            Element::Button { glyph: 'x', on: true, action: 1 },
        ]
    }

    #[test]
    fn text_takes_up_the_difference_in_width() {
        let (theme, mut canvas) = (Theme::new(96, false), Canvas::new(8, 8).unwrap());
        let most = theme.widths(&song(), 1.0).most;
        assert!((189..=162 + 26 + 120).contains(&most), "{most}");
        assert_eq!(theme.widths(&song(), 1.0), Widths { ideal: 162 + 26, readable: 60 + 26, most });
        for width in [86, 188, 300] {
            let hits = theme.paint(&mut canvas, &song(), (width, 48), 1.0, Some(1)).unwrap();
            assert_eq!(hits.iter().map(|h| (h.left, h.right)).collect::<Vec<_>>(), [(0, width - 26), (width - 26, width)]);
        }
    }

    #[test]
    fn long_lyrics_use_both_lines() {
        let theme = Theme::new(96, false);
        let line = "Kau bangun untuk bertaruh, hari belum selesai";
        assert_eq!(theme.fold_line(line, 999.0), None);
        let (top, bottom) = theme.fold_line(line, 150.0).unwrap();
        assert_eq!(format!("{top} {bottom}"), line);
        assert!(theme.measure(Face::Strong, 11.5, top) <= 150.0);
        // Satu kata yang terlalu panjang dipotong elipsis seperti biasa.
        assert_eq!(theme.fold_line("Supercalifragilistic", 40.0), None);
        // Lebarnya tidak ikut panjang barisnya.
        let width = |line: &str| theme.widths(&[Element::Lyric { line: line.into(), below: String::new(), max_width: 220, action: 0 }], 1.0);
        assert_eq!(width("a"), width(line));
    }

    #[test]
    fn only_lone_icons_are_keys() {
        let icon = |action| Element::Icon { glyph: 'x', action };
        assert!(Element::is_key(&song(), 1) && !Element::is_key(&song(), 0));
        assert!(Element::is_key(&[icon(3)], 3) && !Element::is_key(&[icon(3), icon(3)], 3));
        assert!(!Element::is_key(&[icon(NOTHING)], NOTHING));
    }

    #[test]
    fn a_pressed_button_looks_different_from_a_pointed_one() {
        let (theme, mut canvas) = (Theme::new(96, false), Canvas::new(8, 8).unwrap());
        let mut draw = |feel: Option<Feel>| {
            theme.touch.set(feel.map(|feel| Touched { action: 1, feel }));
            theme.paint(&mut canvas, &song(), (188, 48), 1.0, None).unwrap();
            canvas.pixels().iter().map(|p| u64::from(p >> 24)).sum::<u64>()
        };
        let (rest, lit, down) = (draw(None), draw(Some(Feel::LIT)), draw(Some(Feel { glow: 1.0, press: 1.0 })));
        assert!(rest < lit && lit != down, "{rest} {lit} {down}");
        assert!(draw(Some(Feel { glow: 0.5, press: 0.0 })) < lit);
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
        for shape in [Shape::Bar, Shape::Ring, Shape::Line, Shape::Graph, Shape::Text, Shape::Area, Shape::Arc, Shape::Segments, Shape::Fill] {
            for label in [true, false] {
                let look = Look::new(shape, "auto", label, false);
                let width = theme.gauge_width("CPU", "100%", &look);
                let text = if matches!(shape, Shape::Ring | Shape::Arc) { 0.0 } else { theme.measure(Face::Strong, value_size(&look), "100%") };
                assert!(width >= text + theme.px(2.0 * PAD) - 1.0 || shape == Shape::Line, "{look:?}");
                assert!(width < theme.px(150.0), "{look:?}");
            }
        }
    }
}
