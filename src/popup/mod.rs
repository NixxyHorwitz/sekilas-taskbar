//! Pop-up yang muncul di atas taskbar saat sebuah modul diklik.
//!
//! Isinya digambar dengan kanvas yang sama dengan widget, jadi tidak perlu pustaka UI dan
//! tidak memakan memori selama tertutup.

pub mod drawer;
mod input;
pub mod media;
pub mod menu;
pub mod todo;
pub mod update;
pub mod weather;

use crate::canvas::{Area, Canvas};
use crate::config::Config;
use crate::modules::Module;
use crate::render::{BRAND, Face, Theme};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Ruang untuk bayangan di sekeliling pop-up.
const MARGIN: f32 = 18.0;
/// Jarak ke tepi atas taskbar.
const LIFT: f32 = 10.0;

pub enum Response {
    Stay,
    Close,
    /// Tutup, lalu buka halaman ini di jendela pengaturan.
    Settings(&'static str),
    /// Teruskan klik ke modul dengan indeks ini.
    Press(usize, u32),
    /// Jalankan perintah dari menu klik kanan.
    Run { command: menu::Command, close: bool },
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Enter,
    Left,
    Right,
    Home,
    End,
    Delete,
}

pub trait Panel {
    /// Ukuran isi dalam piksel layar.
    fn size(&self, theme: &Theme) -> (f32, f32);
    fn paint(&mut self, p: &mut Painter, frame: Area);
    fn click(&mut self, action: u32) -> Response;
    fn key(&mut self, _key: Key) {}
    fn typed(&mut self, _character: char) {}
    fn scroll(&mut self, _pixels: f32) {}
    /// Sedang ada gerakan yang perlu digambar terus.
    fn moving(&self) -> bool {
        false
    }
    /// Menyegarkan data. `true` berarti perlu digambar ulang.
    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        false
    }
    /// Putaran kipas per detik, kalau ada kipas yang tampil.
    fn spin(&self) -> Option<f32> {
        None
    }
    /// Tetap terbuka sampai dijawab, walaupun Windows tidak memberinya fokus.
    fn stays(&self) -> bool {
        false
    }
    /// Modul yang digambar di bagian `action`, untuk menu klik kanan.
    fn module_at(&self, _action: u32) -> Option<usize> {
        None
    }
    /// Kursor teks perlu berkedip.
    fn blink(&mut self) -> bool {
        false
    }
}

/// Alat gambar untuk isi pop-up. Mencatat juga bagian mana yang bisa diklik.
pub struct Painter<'a> {
    pub canvas: &'a mut Canvas,
    pub theme: &'a Theme,
    pub hover: Option<u32>,
    hits: Vec<(Area, u32)>,
    clip: Option<Area>,
}

impl Painter<'_> {
    pub fn px(&self, value: f32) -> f32 {
        self.theme.px(value)
    }

    /// Biru ikon Sekilas, disesuaikan supaya terbaca di latar pop-up.
    pub fn accent(&self) -> u32 {
        if self.theme.is_light() { 0xFF1A63E6 } else { 0xFF6BA5FF }
    }

    /// Mengisi `a` dengan biru ikon Sekilas.
    pub fn brand(&mut self, a: Area, radius: f32) {
        self.canvas.fill(a, radius, BRAND);
    }

    pub fn text(&mut self, (face, size): (Face, f32), text: &str, a: Area, color: u32, align: DRAW_TEXT_FORMAT) {
        self.canvas.text(self.theme.font(face, size), text, a, color, align | DT_END_ELLIPSIS);
    }

    pub fn icon(&mut self, glyph: char, size: f32, a: Area, color: u32) {
        self.canvas.text(self.theme.font(Face::Icon, size), &glyph.to_string(), a, color, DT_CENTER);
    }

    /// Menandai `a` bisa diklik, dan mengembalikan apakah mouse sedang di atasnya.
    pub fn hit(&mut self, a: Area, action: u32) -> bool {
        let a = match self.clip {
            Some(clip) => {
                let (top, bottom) = (a.y.max(clip.y), (a.y + a.h).min(clip.y + clip.h));
                Area { y: top, h: bottom - top, ..a }
            }
            None => a,
        };
        if a.h > 0.0 {
            self.hits.push((a, action));
        }
        self.hover == Some(action)
    }

    /// Tombol teks dengan latar yang muncul saat disentuh mouse.
    pub fn button(&mut self, text: &str, a: Area, color: u32, action: u32) {
        if self.hit(a, action) {
            self.canvas.fill(a, self.px(5.0), self.theme.ink(0x14));
        }
        self.text((Face::Text, 11.5), text, a, color, DT_CENTER);
    }

    pub fn icon_button(&mut self, glyph: char, a: Area, action: u32) {
        let hover = self.hit(a, action);
        if hover {
            self.canvas.fill(a, self.px(5.0), self.theme.ink(0x18));
        }
        self.icon(glyph, 11.0, a, self.theme.ink(if hover { 0xFF } else { 0x90 }));
    }

    pub fn clip(&mut self, a: Option<Area>) {
        self.clip = a;
        self.canvas.set_clip(a);
    }
}

pub struct Popup {
    pub hwnd: HWND,
    /// Indeks modul di taskbar yang ditempelinya.
    pub slot: usize,
    /// Dibuka dengan klik, jadi hanya tertutup oleh klik di luar atau Esc.
    pub pinned: bool,
    /// Pernah menerima fokus, jadi kehilangan fokus berarti pengguna mengklik di tempat lain.
    pub focused: bool,
    /// Berapa kali berturut-turut mouse terlihat di luar pop-up yang dibuka dengan hover.
    pub away: u32,
    panel: Box<dyn Panel>,
    canvas: Canvas,
    hits: Vec<(Area, u32)>,
    hover: Option<u32>,
    /// Paruh pertama karakter di luar BMP, misalnya emoji.
    surrogate: Option<u16>,
    opened: Instant,
    /// Tempat akhirnya di layar, sebelum digeser animasi pembuka.
    at: POINT,
    /// Lebar gambar terakhir.
    width: i32,
}

/// Lama animasi muncul.
const OPENING: Duration = Duration::from_millis(150);

/// Cepat di awal, melambat di akhir.
pub fn ease(start: Instant, length: Duration) -> f32 {
    let left = 1.0 - (start.elapsed().as_secs_f32() / length.as_secs_f32()).min(1.0);
    1.0 - left * left * left
}

impl Popup {
    /// Mencatat apakah Windows memberi fokus. Tanpa fokus, pop-up biasa ditutup saat mouse menjauh.
    pub fn pin(&mut self, focused: bool) {
        self.focused = focused;
        self.pinned = focused || self.panel.stays();
    }

    pub fn new(hwnd: HWND, slot: usize, pinned: bool, panel: Box<dyn Panel>) -> Option<Self> {
        let canvas = Canvas::new(8, 8)?;
        Some(Self {
            hwnd,
            slot,
            pinned,
            focused: false,
            away: 0,
            panel,
            canvas,
            hits: Vec::new(),
            hover: None,
            surrogate: None,
            opened: Instant::now(),
            at: POINT::default(),
            width: 0,
        })
    }

    /// Menggambar ulang dan menempatkannya di atas `widget`, tanpa keluar dari lebar `bar`.
    pub fn show(&mut self, theme: &Theme, widget: RECT, bar: RECT) -> Option<()> {
        let (width, height) = self.panel.size(theme);
        let margin = theme.px(MARGIN).round();
        let size = SIZE { cx: (width + 2.0 * margin).ceil() as i32, cy: (height + 2.0 * margin).ceil() as i32 };
        self.canvas.reset(size.cx, size.cy)?;

        let frame = Area::new(margin, margin, width, height);
        let radius = theme.px(12.0);
        let (back, edge) = if theme.is_light() { (0xFFFBFBFD, 0x22000000) } else { (0xFF1D1E24, 0x26FFFFFF) };
        self.canvas.shadow(Area { y: frame.y + theme.px(3.0), ..frame }, radius, theme.px(14.0), 0x70000000);
        self.canvas.fill(frame, radius, back);
        let inner = Area::new(frame.x + 1.0, frame.y + 1.0, frame.w - 2.0, frame.h - 2.0);
        self.canvas.fill(frame, radius, edge);
        self.canvas.fill(inner, radius - 1.0, back);

        let mut painter =
            Painter { canvas: &mut self.canvas, theme, hover: self.hover, hits: Vec::new(), clip: None };
        self.panel.paint(&mut painter, frame);
        self.hits = painter.hits;

        let gap = theme.px(LIFT) as i32;
        let centre = (widget.left + widget.right) / 2;
        let edge = gap - margin as i32;
        let x = (centre - size.cx / 2).min(bar.right - size.cx - edge).max(bar.left + edge);
        // Modulnya bisa melebar selagi diatur, tapi tombol di bawah mouse tidak boleh ikut bergeser.
        let x = if std::mem::replace(&mut self.width, size.cx) == size.cx { self.at.x } else { x };
        self.at = POINT { x, y: bar.top - gap + margin as i32 - size.cy };
        self.present(theme)
    }

    /// Menampilkan gambar terakhir. Animasi pembuka cukup mengulang bagian ini.
    pub fn present(&self, theme: &Theme) -> Option<()> {
        let shown = ease(self.opened, OPENING);
        let at = POINT { y: self.at.y + (theme.px(10.0) * (1.0 - shown)) as i32, ..self.at };
        let size = self.canvas.size();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            SourceConstantAlpha: (shown * 255.0) as u8,
            AlphaFormat: AC_SRC_ALPHA as u8,
            ..Default::default()
        };
        unsafe {
            let (dc, origin) = (self.canvas.dc(), POINT::default());
            UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&size), dc, Some(&origin), COLORREF(0), Some(&blend), ULW_ALPHA)
        }
        .ok()
    }

    pub fn opening(&self) -> bool {
        self.opened.elapsed() < OPENING + Duration::from_millis(20)
    }

    pub fn moving(&self) -> bool {
        self.panel.moving()
    }

    pub fn refresh(&mut self, modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        self.panel.refresh(modules, cfg)
    }

    pub fn spin(&self) -> Option<f32> {
        self.panel.spin()
    }

    pub fn module_at(&self, x: i32, y: i32) -> Option<usize> {
        self.panel.module_at(self.at(x, y)?)
    }

    fn at(&self, x: i32, y: i32) -> Option<u32> {
        let (x, y) = (x as f32, y as f32);
        let inside = |a: &Area| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h;
        // Yang digambar belakangan ada di atas.
        self.hits.iter().rev().find(|(a, _)| inside(a)).map(|&(_, action)| action)
    }

    /// `true` berarti tampilannya berubah.
    pub fn mouse_move(&mut self, x: i32, y: i32) -> bool {
        let hover = self.at(x, y);
        std::mem::replace(&mut self.hover, hover) != hover
    }

    pub fn click(&mut self, x: i32, y: i32) -> Response {
        self.at(x, y).map_or(Response::Stay, |action| self.panel.click(action))
    }

    pub fn key(&mut self, key: Key) {
        self.panel.key(key);
    }

    pub fn typed(&mut self, unit: u16) {
        if (0xD800..0xDC00).contains(&unit) {
            self.surrogate = Some(unit);
            return;
        }
        let units = self.surrogate.take().into_iter().chain([unit]);
        for character in char::decode_utf16(units).flatten() {
            self.panel.typed(character);
        }
    }

    pub fn scroll(&mut self, pixels: f32) {
        self.panel.scroll(pixels);
    }

    pub fn blink(&mut self) -> bool {
        self.panel.blink()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Menggambar panel ke memori, untuk memeriksa letak bagian yang bisa diklik.
    pub fn render(panel: &mut dyn Panel, hover: Option<u32>) -> (Vec<(Area, u32)>, (f32, f32)) {
        let theme = Theme::new(96, false);
        let size = panel.size(&theme);
        let mut canvas = Canvas::new(size.0 as i32, size.1 as i32).unwrap();
        let mut p = Painter { canvas: &mut canvas, theme: &theme, hover, hits: Vec::new(), clip: None };
        panel.paint(&mut p, Area::new(0.0, 0.0, size.0, size.1));
        (p.hits, size)
    }

    #[test]
    fn clipped_rows_cannot_be_clicked_outside_the_list() {
        let theme = Theme::new(96, false);
        let mut canvas = Canvas::new(100, 100).unwrap();
        let mut p = Painter { canvas: &mut canvas, theme: &theme, hover: None, hits: Vec::new(), clip: None };
        p.clip(Some(Area::new(0.0, 20.0, 100.0, 40.0)));
        p.hit(Area::new(0.0, 0.0, 100.0, 15.0), 1);
        p.hit(Area::new(0.0, 10.0, 100.0, 20.0), 2);
        p.clip(None);
        p.hit(Area::new(0.0, 0.0, 100.0, 10.0), 3);
        let seen: Vec<_> = p.hits.iter().map(|(a, id)| (a.y, a.h, *id)).collect();
        assert_eq!(seen, [(20.0, 10.0, 2), (0.0, 10.0, 3)]);
    }
}
