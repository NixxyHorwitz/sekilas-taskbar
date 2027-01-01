//! Pop-up yang muncul di atas taskbar saat sebuah modul diklik.
//!
//! Isinya digambar dengan kanvas yang sama dengan widget, jadi tidak perlu pustaka UI dan
//! tidak memakan memori selama tertutup.

pub mod actions;
pub mod audio;
pub mod calendar;
pub mod clipboard;
pub mod drawer;
pub mod guard;
mod input;
pub mod media;
pub mod menu;
pub mod pomodoro;
pub mod prayer;
pub mod privacy;
pub mod quake;
pub mod shelf;
pub mod system;
pub mod todo;
pub mod update;
pub mod weather;
pub mod work;

use crate::canvas::{Area, Canvas};
use crate::config::Config;
use crate::modules::Module;
use crate::paint::Coat;
use crate::platform;
use crate::render::{BRAND, Face, Theme};
use crate::shelf::Item;
use crate::touch::{Feel, Touch, Touched};
use crate::widget::FRAME_MS;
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
    /// Tutup, lalu tempelkan salinan ini di aplikasi yang tadi dipakai.
    Paste(String),
    /// Jalankan perintah dari menu klik kanan.
    Run { command: menu::Command, close: bool },
}

#[derive(Clone, Copy, PartialEq)]
pub enum Key {
    Enter,
    Up,
    Down,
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
    /// Yang harus dilakukan setelah sebuah tombol ditekan.
    fn reply(&mut self) -> Response {
        Response::Stay
    }
    fn typed(&mut self, _character: char) {}
    fn scroll(&mut self, _pixels: f32) {}
    /// Bagian ini bisa ditarik, seperti penggeser volume.
    fn drags(&self, _action: u32) -> bool {
        false
    }
    /// Jeda antar gambar dalam milidetik, selama ada yang bergerak terus.
    fn pace(&self) -> Option<u32> {
        None
    }
    /// Menggambar ulang bagian yang bergerak saja, lalu mengembalikan letaknya. `None` berarti
    /// seluruh pop-up harus digambar.
    fn live(&mut self, _p: &mut Painter, _frame: Area) -> Option<Area> {
        None
    }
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
    /// Menerima yang diseret dari aplikasi lain.
    fn catches(&self) -> bool {
        false
    }
    /// Tetap terbuka saat pengguna pindah ke aplikasi lain.
    fn sticky(&self) -> bool {
        false
    }
    /// Yang ikut terbawa kalau bagian `action` diseret keluar.
    fn lifts(&self, _action: u32) -> Vec<Item> {
        Vec::new()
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

/// Warna dasar pop-up.
fn backdrop(theme: &Theme) -> u32 {
    if theme.is_light() { 0xFFFBFBFD } else { 0xFF1D1E24 }
}

/// Alat gambar untuk isi pop-up. Mencatat juga bagian mana yang bisa diklik.
pub struct Painter<'a> {
    pub canvas: &'a mut Canvas,
    pub theme: &'a Theme,
    pub hover: Option<u32>,
    hits: Vec<(Area, u32)>,
    clip: Option<Area>,
    /// Tombol yang sedang bergerak.
    touched: Option<Touched>,
    /// Semua tombol yang punya gerakan.
    keys: Vec<u32>,
}

impl<'a> Painter<'a> {
    fn new(canvas: &'a mut Canvas, theme: &'a Theme, hover: Option<u32>) -> Self {
        Self { canvas, theme, hover, hits: Vec::new(), clip: None, touched: None, keys: Vec::new() }
    }

    pub fn px(&self, value: f32) -> f32 {
        self.theme.px(value)
    }

    pub fn back(&self) -> u32 {
        backdrop(self.theme)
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

    /// Seperti `hit`, untuk tombol yang menyala dan tertekan dengan gerakan.
    pub fn key(&mut self, a: Area, action: u32) -> Feel {
        let hover = self.hit(a, action);
        self.keys.push(action);
        match self.touched {
            Some(touched) if touched.action == action => touched.feel,
            _ if hover => Feel::LIT,
            _ => Feel::default(),
        }
    }

    /// Lingkaran atau kotak di belakang ikon, mengikuti gerakan tombolnya.
    pub fn key_back(&mut self, a: Area, radius: f32, feel: Feel) {
        if feel.back() > 0 {
            let (w, h) = (a.w * feel.scale(), a.h * feel.scale());
            let back = Area::new(a.x + (a.w - w) / 2.0, a.y + (a.h - h) / 2.0, w, h);
            self.canvas.fill(back, radius, self.theme.ink(feel.back()));
        }
    }

    /// Tombol teks dengan latar yang muncul saat disentuh mouse.
    pub fn button(&mut self, text: &str, a: Area, color: u32, action: u32) {
        if self.hit(a, action) {
            self.canvas.fill(a, self.px(5.0), self.theme.ink(0x14));
        }
        self.text((Face::Text, 11.5), text, a, color, DT_CENTER);
    }

    pub fn icon_button(&mut self, glyph: char, a: Area, action: u32) {
        let feel = self.key(a, action);
        self.key_back(a, self.px(5.0), feel);
        self.icon(glyph, feel.icon(11.0), a, self.theme.ink(feel.alpha(0x90)));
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
    /// Dibuka dari notifikasi, jadi mouse-nya masih di tempat lain.
    pub invited: bool,
    /// Dibuka dengan shortcut, jadi shortcut yang sama menutupnya.
    pub keyed: bool,
    panel: Box<dyn Panel>,
    canvas: Canvas,
    hits: Vec<(Area, u32)>,
    hover: Option<u32>,
    touch: Touch,
    keys: Vec<u32>,
    /// Tempat mouse mulai menekan sesuatu yang bisa diseret keluar.
    lifted: Option<(i32, i32)>,
    /// Tinggi mouse saat mulai menarik penggeser.
    held: Option<i32>,
    /// Paruh pertama karakter di luar BMP, misalnya emoji.
    surrogate: Option<u16>,
    opened: Instant,
    /// Tempat akhirnya di layar, sebelum digeser animasi pembuka.
    at: POINT,
    /// Lebar gambar terakhir.
    width: i32,
    /// Modul pemilik pop-up, yang warnanya dipakai.
    pub owner: Option<&'static str>,
    coat: Coat,
}

/// Lama animasi muncul.
const OPENING: Duration = Duration::from_millis(150);
/// Pop-up dari notifikasi ditunggu selama ini sebelum menutup sendiri.
const PATIENCE: Duration = Duration::from_secs(20);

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
            invited: false,
            keyed: false,
            panel,
            canvas,
            hits: Vec::new(),
            hover: None,
            touch: Touch::default(),
            keys: Vec::new(),
            lifted: None,
            held: None,
            surrogate: None,
            opened: Instant::now(),
            at: POINT::default(),
            width: 0,
            owner: None,
            coat: Coat::default(),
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
        let (back, edge) = (backdrop(theme), if theme.is_light() { 0x22000000 } else { 0x26FFFFFF });
        self.canvas.shadow(Area { y: frame.y + theme.px(3.0), ..frame }, radius, theme.px(14.0), 0x70000000);
        self.canvas.fill(frame, radius, back);
        let inner = Area::new(frame.x + 1.0, frame.y + 1.0, frame.w - 2.0, frame.h - 2.0);
        self.canvas.fill(frame, radius, edge);
        self.canvas.fill(inner, radius - 1.0, back);

        let now = Instant::now();
        self.touch.settle(now);
        self.coat.wear(theme, &mut self.canvas);
        let mut painter = Painter::new(&mut self.canvas, theme, self.hover);
        painter.touched = self.touch.now(now);
        self.panel.paint(&mut painter, frame);
        (self.hits, self.keys) = (painter.hits, painter.keys);
        Coat::default().wear(theme, &mut self.canvas);

        let gap = theme.px(LIFT) as i32;
        let centre = (widget.left + widget.right) / 2;
        let edge = gap - margin as i32;
        let x = (centre - size.cx / 2).min(bar.right - size.cx - edge).max(bar.left + edge);
        // Modulnya bisa melebar selagi diatur, tapi tombol di bawah mouse tidak boleh ikut bergeser.
        let x = if std::mem::replace(&mut self.width, size.cx) == size.cx { self.at.x } else { x };
        self.at = POINT { x, y: bar.top - gap + margin as i32 - size.cy };
        self.present(theme)
    }

    /// Satu gambar berikutnya. Yang diam tidak ikut digambar kalau panelnya bisa memisahkannya.
    pub fn step(&mut self, theme: &Theme) -> bool {
        let margin = theme.px(MARGIN).round();
        let (width, height) = self.panel.size(theme);
        let size = self.canvas.size();
        if (width + 2.0 * margin).ceil() as i32 != size.cx || (height + 2.0 * margin).ceil() as i32 != size.cy {
            return false;
        }
        self.coat.wear(theme, &mut self.canvas);
        let changed = self.panel.live(&mut Painter::new(&mut self.canvas, theme, self.hover), Area::new(margin, margin, width, height));
        Coat::default().wear(theme, &mut self.canvas);
        let Some(a) = changed else { return false };
        let dirty = RECT {
            left: a.x.floor() as i32,
            top: a.y.floor() as i32,
            right: (a.x + a.w).ceil() as i32,
            bottom: (a.y + a.h).ceil() as i32,
        };
        self.send(theme, Some(dirty)).is_some()
    }

    /// Menampilkan gambar terakhir. Animasi pembuka cukup mengulang bagian ini.
    pub fn present(&self, theme: &Theme) -> Option<()> {
        self.send(theme, None)
    }

    fn send(&self, theme: &Theme, dirty: Option<RECT>) -> Option<()> {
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
            let info = UPDATELAYEREDWINDOWINFO {
                cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
                pptDst: &at,
                psize: &size,
                hdcSrc: dc,
                pptSrc: &origin,
                pblend: &blend,
                dwFlags: ULW_ALPHA,
                prcDirty: dirty.as_ref().map_or(std::ptr::null(), |r| r),
                ..Default::default()
            };
            UpdateLayeredWindowIndirect(self.hwnd, &info)
        }
        .ok()
        .ok()
    }

    /// Masih memberi waktu supaya mouse sempat sampai ke sini.
    pub fn expecting(&self) -> bool {
        self.invited && self.opened.elapsed() < PATIENCE
    }

    pub fn opening(&self) -> bool {
        self.opened.elapsed() < OPENING + Duration::from_millis(20)
    }

    pub fn moving(&self) -> bool {
        self.panel.moving() || self.touch.moving(Instant::now())
    }

    pub fn refresh(&mut self, modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        let coat = self.owner.map_or(Coat::default(), |id| Coat::of(cfg, id).for_popup());
        let dyed = std::mem::replace(&mut self.coat, coat.clone()) != coat;
        self.panel.refresh(modules, cfg) || dyed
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
        let changed = std::mem::replace(&mut self.hover, hover) != hover;
        if changed {
            let key = hover.filter(|action| self.keys.contains(action));
            self.touch.point(key, platform::animations(), Instant::now());
        }
        changed
    }

    pub fn click(&mut self, x: i32, y: i32) -> Response {
        let Some(action) = self.at(x, y) else { return Response::Stay };
        // Baru dianggap klik setelah dilepas, karena bisa jadi awal dari menyeret.
        if !self.panel.lifts(action).is_empty() {
            self.lifted = Some((x, y));
            return Response::Stay;
        }
        self.held = self.panel.drags(action).then_some(y);
        if self.keys.contains(&action) {
            self.touch.press(Instant::now());
        }
        self.panel.click(action)
    }

    /// Mouse bergerak sambil menekan. Isinya yang harus mulai diseret keluar, kalau sudah cukup jauh.
    pub fn lift(&mut self, x: i32, y: i32, distance: i32) -> Option<Vec<Item>> {
        let (from_x, from_y) = self.lifted?;
        if (x - from_x).abs().max((y - from_y).abs()) < distance {
            return None;
        }
        self.lifted = None;
        Some(self.panel.lifts(self.at(from_x, from_y)?))
    }

    /// Yang tadi ditekan ternyata tidak diseret, jadi itu klik biasa.
    pub fn drop_lift(&mut self) -> Option<Response> {
        let (x, y) = self.lifted.take()?;
        let action = self.at(x, y)?;
        Some(self.panel.click(action))
    }

    pub fn catches(&self) -> bool {
        self.panel.catches()
    }

    /// Dibuka dengan klik dan boleh ditinggal ke aplikasi lain.
    pub fn sticky(&self) -> bool {
        self.pinned && self.panel.sticky()
    }

    /// Menarik penggeser. Mouse boleh naik turun selama tombolnya masih ditekan.
    pub fn drag(&mut self, x: i32) -> Option<Response> {
        let action = self.at(x, self.held?).filter(|a| self.panel.drags(*a))?;
        Some(self.panel.click(action))
    }

    /// Letak semua bagian yang bisa diklik, untuk uji otomatis.
    #[cfg(debug_assertions)]
    pub fn hits(&self) -> &[(Area, u32)] {
        &self.hits
    }

    /// Tombol mouse dilepas. `true` berarti tampilannya berubah.
    pub fn let_go(&mut self) -> bool {
        self.held = None;
        self.touch.release(Instant::now())
    }

    pub fn pace(&self) -> Option<u32> {
        self.panel.pace().into_iter().chain(self.spin().map(|_| FRAME_MS)).min()
    }

    pub fn key(&mut self, key: Key) -> Response {
        self.panel.key(key);
        self.panel.reply()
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
        let mut p = Painter::new(&mut canvas, &theme, hover);
        panel.paint(&mut p, Area::new(0.0, 0.0, size.0, size.1));
        (p.hits, size)
    }

    #[test]
    fn clipped_rows_cannot_be_clicked_outside_the_list() {
        let theme = Theme::new(96, false);
        let mut canvas = Canvas::new(100, 100).unwrap();
        let mut p = Painter::new(&mut canvas, &theme, None);
        p.clip(Some(Area::new(0.0, 20.0, 100.0, 40.0)));
        p.hit(Area::new(0.0, 0.0, 100.0, 15.0), 1);
        p.hit(Area::new(0.0, 10.0, 100.0, 20.0), 2);
        p.clip(None);
        p.hit(Area::new(0.0, 0.0, 100.0, 10.0), 3);
        let seen: Vec<_> = p.hits.iter().map(|(a, id)| (a.y, a.h, *id)).collect();
        assert_eq!(seen, [(20.0, 10.0, 2), (0.0, 10.0, 3)]);
    }

    /// Keadaan yang jarang terjadi, dengan data contoh: `cargo test example_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn example_sheet() {
        use crate::lyrics::{Line, Lyrics};
        use crate::modules::{details::Process, media as song, privacy as private, stats::Sampler, weather as sky};
        use std::sync::{Arc, Mutex};
        let sampler = Sampler::start(&Config { modules: Vec::new(), ..Config::default() });
        let words = ["Lampu kota mulai menyala", "Kita jalan pelan tanpa tujuan", "", "Dan kalau nanti hujan turun lagi sebelum kita sempat pulang", "Biar saja, kita berteduh", "Sampai reda"];
        let lines = (0..18).map(|k| Line { at: Duration::from_secs(k * 8), text: words[k as usize % 6].into() }).collect();
        let mut track = song::example_with_lyrics();
        (track.lyrics, track.seekable) = (Some(Arc::new(Lyrics(lines))), true);
        track.jump(Duration::from_secs(74));
        let (sender, _inbox) = std::sync::mpsc::channel();
        let rain = sky::Rain { start: crate::store::universal() - 5, amounts: vec![0.0, 0.0, 0.3, 1.2, 4.0, 2.5, 0.8, 0.3, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0] };
        let hour = |k: u32| sky::Hour { time: format!("{:02}:00", 14 + k % 10), code: 61, night: false, temperature: 28.0 };
        let day = |k: i64| sky::Day { date: crate::store::today() + k, code: 80, high: 32.0, low: 24.0, rain: 70.0 };
        let report = sky::Report {
            city: "Jakarta".into(), temperature: 29.0, feels_like: 33.0, humidity: 80.0, wind: 9.0, code: 3, night: false,
            hours: (0..16).map(hour).collect(), days: (0..6).map(day).collect(), rain,
        };
        let app = |name: &str, cpu, megabytes: u64| Process { name: name.into(), cpu, memory: megabytes << 20, count: 1 };
        let apps = [app("chrome", 12.0, 4200), app("code", 4.0, 1900), app("discord", 1.0, 620), app("spotify", 2.0, 410), app("explorer", 0.0, 210)];
        let used = |app: &str, device, active, ago| private::Use { app: app.into(), device, active, since: crate::store::universal() - ago };
        let uses = vec![used("Zoom", private::Device::Microphone, true, 2), used("Zoom", private::Device::Camera, true, 2), used("Chrome", private::Device::Microphone, false, 300)];
        let mut panels: Vec<(&str, Box<dyn Panel>)> = vec![
            ("lirik", Box::new(media::MediaPanel::new(Arc::new(Mutex::new(Some(track))), sender))),
            ("hujan", Box::new(weather::WeatherPanel::new(Arc::new(Mutex::new(sky::State::Ready(report))), &Default::default()))),
            ("tugas", Box::new(todo::TodoPanel::example())),
            ("penjaga", Box::new(guard::GuardPanel::example(sampler, &apps))),
            ("clipboard", Box::new(clipboard::tests::example().0)),
            ("kerja", Box::new(work::WorkPanel::example(false))),
            ("rak", Box::new(shelf::ShelfPanel::example(7, false))),
            ("rak-lepas", Box::new(shelf::ShelfPanel::example(4, true))),
            ("rak-kosong", Box::new(shelf::ShelfPanel::example(0, false))),
            ("kerja-minggu", Box::new(work::WorkPanel::example(true))),
            ("pomodoro", Box::new(pomodoro::PomodoroPanel::example(pomodoro_timer()))),
            ("privasi", Box::new(privacy::PrivacyPanel::new(Arc::new(Mutex::new(uses))))),
        ];
        for (name, panel) in &mut panels {
            for light in [false, true] {
                save(panel.as_mut(), light, &format!("contoh-{name}"));
            }
        }
    }

    fn pomodoro_timer() -> crate::modules::Timer {
        use crate::modules::{self, Detail, Element};
        let cfg = Config { modules: Vec::new(), ..Config::default() };
        let all = modules::all(&cfg);
        let view = all.iter().find(|m| m.id() == "pomodoro").unwrap().view(&cfg, Detail::Full).pop();
        let Some(Element::Timer(timer)) = view else { panic!() };
        modules::Timer { time: "17:30".into(), level: 0.7, done: 2, running: true, ..timer }
    }

    /// Menyimpan gambar panel ke folder sementara.
    pub fn save(panel: &mut dyn Panel, light: bool, name: &str) {
        let theme = Theme::new(96, light);
        let back = if light { 0xFFFBFBFD } else { 0xFF1D1E24 };
        let size = panel.size(&theme);
        let (w, h) = (size.0 as i32, size.1 as i32);
        let mut canvas = Canvas::new(w, h).unwrap();
        let frame = Area::new(0.0, 0.0, size.0, size.1);
        canvas.fill(frame, 0.0, back);
        let mut p = Painter::new(&mut canvas, &theme, Some(2));
        panel.paint(&mut p, frame);
        let mut bmp = b"BM".to_vec();
        for value in [54 + w * h * 4, 0, 54, 40, w, -h, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            bmp.extend(value.to_le_bytes());
        }
        bmp.extend(canvas.pixels().into_iter().flat_map(u32::to_le_bytes));
        let file = format!("menu-{}-{}.bmp", if light { "terang" } else { "gelap" }, name.replace(['&', ' '], ""));
        std::fs::write(std::env::temp_dir().join(file), bmp).unwrap();
    }

    /// Semua pop-up selain menu: `cargo test panel_sheet -- --ignored`.
    #[test]
    #[ignore]
    fn panel_sheet() {
        use crate::config::STATS;
        use crate::modules;
        let mut cfg = Config { modules: Vec::new(), ..Config::default() };
        cfg.weather.city = "Jakarta".into();
        let mut all = modules::all(&cfg);
        cfg.modules = modules::IDS.map(String::from).to_vec();
        cfg.system.items = STATS.map(String::from).to_vec();
        cfg.drawer.items = ["todo", "clock", "volume", "calendar"].map(String::from).to_vec();
        cfg.countdown.date = "2027-06-01".into();
        for module in &mut all {
            module.tick(&cfg);
        }
        let mut panels: Vec<_> = all.iter().filter_map(|m| m.popup(&cfg).map(|p| (m.id(), p))).collect();
        let start = std::time::Instant::now();
        while start.elapsed().as_secs() < 8 {
            for module in &mut all {
                module.tick(&cfg);
            }
            for (_, panel) in &mut panels {
                panel.refresh(&all, &cfg);
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        for (id, panel) in &mut panels {
            for light in [false, true] {
                save(panel.as_mut(), light, &format!("panel-{id}"));
            }
        }
    }
}
