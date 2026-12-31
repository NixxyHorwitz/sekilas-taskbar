//! Mesin widget: menempelkan modul ke taskbar Windows 11.
//!
//! Tiap modul punya window kecil sendiri yang menjadi anak taskbar milik Explorer.
//! Akibatnya antrean input keduanya tersambung: kalau thread UI ini macet, taskbar ikut
//! macet. Karena itu semua pekerjaan lambat ada di thread lain (lihat `modules`).

use crate::canvas::Canvas;
use crate::config::{Config, DRAWER, Display, ZOOM};
use crate::layout::{Space, Spot};
use crate::lineup::Lineup;
use crate::modules::{self, Clicked, Element, Module};
use crate::popup::menu::{Command, MenuPanel};
use crate::popup::update::UpdatePanel;
use crate::popup::{Key, Panel, Popup, Response};
use crate::render::{Hit, Theme, Widths};
use crate::taskbar::{self, Taskbar};
use crate::platform;
use crate::update;
use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL,
    VK_DELETE, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT,
};
use windows::Win32::UI::Shell::NIN_BALLOONUSERCLICK;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

pub const MAIN_CLASS: PCWSTR = w!("SekilasMain");
const WIDGET_CLASS: PCWSTR = w!("SekilasWidget");
const POPUP_CLASS: PCWSTR = w!("SekilasPopup");
const WM_MOUSELEAVE: u32 = 0x02A3;
const TICK_MS: u32 = 500;
/// Tema dan file konfigurasi cukup diperiksa tiap beberapa tick.
const SLOW_EVERY: u32 = 4;
/// Jeda antar gambar animasi kipas.
pub const FRAME_MS: u32 = 40;
/// Lama mouse harus diam di modul sebelum pop-upnya terbuka sendiri.
const HOVER_MS: u32 = 250;

/// Pemeriksaan versi pertama menunggu sebentar supaya tidak membebani saat Windows baru menyala.
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// Pengganti nomor modul untuk menu yang dibuka dari ikon tray.
const TRAY: usize = usize::MAX;

// Nomor timer.
const TICK: usize = 1;
const FRAME: usize = 2;
const HOVER: usize = 3;
const MOTION: usize = 4;

/// Jeda antar gambar animasi pop-up, yang hanya berjalan sepersekian detik.
const MOTION_MS: u32 = 15;
/// Gerakan mouse yang lebih pendek dari ini dianggap klik, bukan geser.
const DRAG_START: i32 = 5;

/// Dikirim Explorer ke semua window saat taskbar dibuat ulang.
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Beberapa API mengirim pesan balik ke window kita selagi `App` dipinjam.
/// Pesan seperti itu dilewati saja; tick berikutnya akan menyusul.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(f))
}

struct App {
    main: HWND,
    bar: Option<Taskbar>,
    cfg: Config,
    /// Waktu perubahan `config.toml` yang terakhir dibaca atau ditulis.
    cfg_stamp: Option<SystemTime>,
    modules: Vec<Box<dyn Module>>,
    /// Satu per modul, dengan indeks yang sama.
    slots: Vec<Slot>,
    theme: Theme,
    /// Dipakai bergantian oleh semua modul.
    canvas: Canvas,
    light: bool,
    drag: Option<Drag>,
    ticks: u32,
    popup: Option<Popup>,
    /// Pop-up yang baru tertutup karena taskbar diklik, supaya klik itu tidak membukanya lagi.
    closed: Option<(usize, Instant)>,
    /// Modul yang sedang ditunjuk mouse dan akan dibuka pop-upnya.
    waiting: Option<usize>,
    /// Kapan mencari versi baru lagi.
    next_check: Instant,
    /// Versi yang sudah diberitahukan sejak widget menyala.
    announced: String,
    /// Notifikasi terakhir adalah tentang versi baru, jadi mengkliknya membuka tawarannya.
    offering: bool,
    /// Tempat ikon tray, untuk menempatkan menu umum.
    tray: RECT,
    /// Waktu gambar animasi terakhir. Kosong berarti timernya mati.
    frame: Option<Instant>,
    fullscreen: bool,
}

/// Window milik satu modul beserta apa yang sedang ditampilkannya.
#[derive(Default)]
struct Slot {
    hwnd: HWND,
    /// Semua tingkat tampilan yang boleh dipakai, dari yang paling rinci, beserta lebarnya.
    levels: Vec<Vec<Element>>,
    widths: Vec<Widths>,
    zoom: f32,
    spot: Option<Spot>,
    hits: Vec<Hit>,
    /// Aksi yang sedang ditunjuk mouse.
    hover: Option<u32>,
    dirty: bool,
}

impl Slot {
    /// Yang sedang terlihat di taskbar.
    fn elements(&self) -> &[Element] {
        self.spot.and_then(|spot| self.levels.get(spot.level)).map_or(&[], Vec::as_slice)
    }
}

struct Drag {
    slot: usize,
    /// Titik di dalam widget yang dipegang mouse.
    grip: i32,
    moved: bool,
}

impl App {
    fn new(main: HWND) -> Option<Self> {
        let cfg = Config::load().unwrap_or_else(|error| {
            config_warning(main, &error);
            Config::default()
        });
        let modules = modules::all(&cfg);
        let light = platform::taskbar_is_light();
        Some(Self {
            main,
            bar: None,
            cfg_stamp: Config::modified(),
            slots: modules.iter().map(|_| Slot::default()).collect(),
            modules,
            cfg,
            theme: Theme::new(96, light),
            canvas: Canvas::new(256, 48)?,
            light,
            drag: None,
            ticks: 0,
            popup: None,
            closed: None,
            waiting: None,
            next_check: Instant::now() + FIRST_CHECK,
            announced: String::new(),
            offering: false,
            tray: RECT::default(),
            frame: None,
            fullscreen: false,
        })
    }

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % SLOW_EVERY == 0 {
            self.light = platform::taskbar_is_light();
            self.fullscreen = platform::fullscreen_app_running();
            self.reload_config();
            self.look_for_update();
        }
        if let Some(popup) = &mut self.popup {
            // Jaga-jaga kalau pemberitahuan pindah window terlewat.
            if popup.focused && unsafe { GetForegroundWindow() } != popup.hwnd {
                self.close_popup();
            } else if popup.pinned && popup.blink() {
                self.show_popup();
            }
        }
        self.update();
    }

    fn look_for_update(&mut self) {
        if !self.cfg.updates.check {
            return;
        }
        if Instant::now() >= self.next_check {
            self.next_check = Instant::now() + update::EVERY;
            update::check();
        }
        if let update::Stage::Available(release) = update::stage() {
            if release.version != self.announced && release.version != self.cfg.updates.skipped && !self.fullscreen {
                let title = format!("Sekilas {} tersedia", release.version);
                platform::notify(self.main, &title, "Klik di sini untuk melihat isinya dan memperbarui.", false);
                self.announced = release.version;
                self.offering = true;
            }
        }
    }

    fn show_update(&mut self) {
        self.open_panel(TRAY, Box::new(UpdatePanel::default()), true);
    }

    fn update(&mut self) {
        for module in &mut self.modules {
            if let Some(notice) = module.tick(&self.cfg) {
                self.offering = false;
                platform::notify(self.main, &notice.title, &notice.body, notice.silent);
            }
        }
        self.refresh();
    }

    fn reload_config(&mut self) {
        let stamp = Config::modified();
        if stamp == self.cfg_stamp || self.drag.is_some() {
            return;
        }
        self.cfg_stamp = stamp;
        match Config::load() {
            Ok(cfg) => self.cfg = cfg,
            // Tetap pakai konfigurasi yang sedang berjalan.
            Err(error) => config_warning(self.main, &error),
        }
        if !self.cfg.enabled {
            unsafe { PostQuitMessage(0) };
        }
    }

    fn save_config(&mut self) {
        self.cfg.save();
        self.cfg_stamp = Config::modified();
    }

    /// Menyamakan window dengan keadaan modul dan taskbar. Hanya menyentuh yang berubah.
    fn refresh(&mut self) {
        let Some(bar) = Taskbar::find() else { return };
        let new_bar = self.bar.is_none_or(|old| old.hwnd != bar.hwnd || old.height != bar.height);
        let new_theme = !self.theme.matches(bar.dpi, self.light);
        if new_theme {
            let turn = self.theme.turn;
            self.theme = Theme::new(bar.dpi, self.light);
            self.theme.turn = turn;
        }
        self.bar = Some(bar);

        for (index, slot) in self.slots.iter_mut().enumerate() {
            let levels = modules::levels(&self.modules, index, &self.cfg);
            let zoom = self.cfg.display(self.modules[index].id()).scale();
            if new_theme || zoom != slot.zoom || levels != slot.levels {
                slot.widths = levels.iter().map(|elements| self.theme.widths(elements, zoom)).collect();
                let level = slot.spot.map_or(0, |s| s.level);
                slot.dirty |= new_theme || zoom != slot.zoom || levels.get(level) != slot.levels.get(level);
                (slot.levels, slot.zoom) = (levels, zoom);
            }
            slot.dirty |= new_bar;
        }

        let dragging = self.drag.as_ref().is_some_and(|d| d.moved);
        if dragging {
            for index in 0..self.slots.len() {
                self.show(index, self.slots[index].spot);
            }
        } else {
            let spots = self.with_lineup(bar.space, |line| line.arrange(&self.cfg));
            for (index, spot) in spots.into_iter().enumerate() {
                self.show(index, spot);
            }
            self.stay_on_top();
        }
        if self.popup.as_mut().is_some_and(|p| p.refresh(&self.modules, &self.cfg)) {
            self.show_popup();
        }
        self.animate();
    }

    /// Menyalakan timer animasi hanya selama ada yang bergerak dan terlihat.
    fn animate(&mut self) {
        let moving = !self.fullscreen && self.spin().is_some();
        unsafe {
            if moving && self.frame.is_none() {
                self.frame = Some(Instant::now());
                SetTimer(self.main, FRAME, FRAME_MS, None);
            } else if !moving && self.frame.take().is_some() {
                let _ = KillTimer(self.main, FRAME);
            }
        }
    }

    /// Putaran kipas yang sedang terlihat, di taskbar atau di dalam laci.
    fn spin(&self) -> Option<f32> {
        let shown = self.slots.iter().flat_map(Slot::elements).find_map(Element::spin);
        shown.or_else(|| self.popup.as_ref()?.spin())
    }

    fn next_frame(&mut self) {
        let Some(speed) = self.spin() else { return };
        let Some(last) = &mut self.frame else { return };
        let now = Instant::now();
        let elapsed = now.duration_since(std::mem::replace(last, now)).as_secs_f32().min(0.2);
        self.theme.turn = (self.theme.turn + speed * elapsed).fract();
        for index in 0..self.slots.len() {
            if self.slots[index].elements().iter().any(|e| e.spin().is_some()) {
                self.slots[index].dirty = true;
                self.show(index, self.slots[index].spot);
            }
        }
        if self.popup.as_ref().is_some_and(|p| p.spin().is_some()) {
            self.show_popup();
        }
    }

    fn with_lineup<R>(&self, space: Space, f: impl FnOnce(Lineup) -> R) -> R {
        let ids: Vec<_> = self.modules.iter().map(|m| m.id()).collect();
        let widths: Vec<_> = self.slots.iter().map(|s| s.widths.clone()).collect();
        f(Lineup { ids: &ids, widths: &widths, space, scale: self.theme.px(1.0) })
    }

    fn show(&mut self, index: usize, spot: Option<Spot>) {
        let Some(bar) = self.bar else { return };
        let slot = &mut self.slots[index];
        // Selama digeser, pilihan tingkatnya bisa berkurang di tengah jalan.
        let spot = spot.filter(|_| !slot.levels.is_empty()).map(|s| Spot { level: s.level.min(slot.levels.len() - 1), ..s });
        unsafe {
            let Some(spot) = spot else {
                if slot.spot.take().is_some() {
                    let _ = ShowWindow(slot.hwnd, SW_HIDE);
                }
                return;
            };
            // Window anak ikut hancur saat Explorer dimulai ulang.
            if !IsWindow(slot.hwnd).as_bool() {
                let Ok(hwnd) = create_widget(bar.hwnd) else { return };
                slot.hwnd = hwnd;
                slot.spot = None;
            }
            let resized = slot.spot.is_none_or(|old| old.width != spot.width || old.level != spot.level);
            if slot.dirty || resized {
                let size = (spot.width, bar.height);
                let canvas = &mut self.canvas;
                let Some(hits) = self.theme.paint(canvas, &slot.levels[spot.level], size, slot.zoom, slot.hover) else { return };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                };
                let _ = UpdateLayeredWindow(
                    slot.hwnd,
                    None,
                    None,
                    Some(&canvas.size()),
                    canvas.dc(),
                    Some(&POINT::default()),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                slot.hits = hits;
                slot.dirty = false;
            }
            if slot.spot.is_none_or(|old| old.x != spot.x || old.width != spot.width) {
                let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(slot.hwnd, HWND_TOP, spot.x, 0, spot.width, bar.height, flags);
            }
            slot.spot = Some(spot);
        }
    }

    /// Explorer kadang menaikkan lapisan XAML-nya ke atas widget.
    fn stay_on_top(&self) {
        let Some(bar) = self.bar else { return };
        let visible = || self.slots.iter().filter(|s| s.spot.is_some());
        let top = unsafe { GetTopWindow(bar.hwnd) }.unwrap_or_default();
        if visible().next().is_none() || visible().any(|s| s.hwnd == top) {
            return;
        }
        for slot in visible() {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            let _ = unsafe { SetWindowPos(slot.hwnd, HWND_TOP, 0, 0, 0, 0, flags) };
        }
    }

    /// Membuka pop-up modul `owner` di atas modul `slot`. Keduanya berbeda untuk isi laci.
    fn open_popup(&mut self, slot: usize, owner: usize, pinned: bool) {
        match self.modules[owner].popup(&self.cfg) {
            Some(panel) => self.open_panel(slot, panel, pinned),
            None => self.close_popup(),
        }
    }

    fn open_panel(&mut self, slot: usize, mut panel: Box<dyn Panel>, pinned: bool) {
        self.close_popup();
        panel.refresh(&self.modules, &self.cfg);
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let Ok(hwnd) = create_window(POPUP_CLASS, ex, WS_POPUP, HWND::default()) else { return };
        self.popup = Popup::new(hwnd, slot, pinned, panel);
        self.show_popup();
        if pinned {
            self.pin_popup();
        } else {
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        if self.popup.as_ref().is_some_and(|p| !p.pinned) {
            unsafe { SetTimer(self.main, HOVER, HOVER_MS, None) };
        }
        self.animate();
    }

    /// Menahan pop-up tetap terbuka sampai pengguna mengklik di tempat lain.
    fn pin_popup(&mut self) {
        let Some(popup) = &mut self.popup else { return };
        unsafe {
            let _ = ShowWindow(popup.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(popup.hwnd);
            let _ = SetFocus(popup.hwnd);
            // Windows bisa menolak memberi fokus. Kalau begitu, tutup saat mouse menjauh.
            popup.focused = GetForegroundWindow() == popup.hwnd;
            popup.pinned = popup.focused;
        }
    }

    fn show_popup(&mut self) {
        let (Some(bar), Some(popup)) = (self.bar, &mut self.popup) else { return };
        let widget = self.slots.get(popup.slot).map_or(self.tray, |slot| rect_of(slot.hwnd));
        let screen = rect_of(bar.hwnd);
        popup.show(&self.theme, widget, screen);
        if popup.opening() || popup.moving() {
            unsafe { SetTimer(self.main, MOTION, MOTION_MS, None) };
        }
    }

    fn popup_frame(&mut self) {
        match &self.popup {
            Some(popup) if popup.moving() => self.show_popup(),
            Some(popup) if popup.opening() => {
                popup.present(&self.theme);
            }
            popup => {
                let settled = popup.is_some();
                let _ = unsafe { KillTimer(self.main, MOTION) };
                // Gambar terakhir, supaya semuanya tepat di tempat akhirnya.
                if settled {
                    self.show_popup();
                }
            }
        }
    }

    fn close_popup(&mut self) {
        if let Some(popup) = self.popup.take() {
            self.closed = Some((popup.slot, Instant::now()));
            let _ = unsafe { DestroyWindow(popup.hwnd) };
        }
    }

    fn respond(&mut self, response: Response) {
        match response {
            Response::Stay => self.show_popup(),
            Response::Close => self.close_popup(),
            Response::Settings(page) => {
                self.close_popup();
                platform::open_settings(page);
            }
            Response::Press(module, action) => {
                let slot = self.popup.as_ref().map(|p| p.slot);
                match self.modules[module].click(action, &self.cfg) {
                    Clicked::OpenSettings => {
                        self.close_popup();
                        platform::open_settings(self.modules[module].id());
                    }
                    Clicked::OpenPopup => self.open_popup(slot.unwrap_or(module), module, true),
                    Clicked::Done => {}
                }
            }
            Response::Run { command, close } => {
                if close {
                    self.close_popup();
                }
                self.run(command);
                self.show_popup();
                return;
            }
        }
        // Isi modul bisa ikut berubah, misalnya jumlah tugas.
        self.update();
    }

    /// Dipanggil berkala selama pop-up hover ditunggu atau terbuka.
    fn hover_timer(&mut self) {
        let cursor = cursor();
        let inside = |hwnd: HWND| {
            let mut r = RECT::default();
            unsafe { GetWindowRect(hwnd, &mut r) }.is_ok()
                && (r.left..r.right).contains(&cursor.x)
                && (r.top..r.bottom).contains(&cursor.y)
        };
        if let Some(index) = self.waiting.take() {
            let mut widget = RECT::default();
            let _ = unsafe { GetWindowRect(self.slots[index].hwnd, &mut widget) };
            let pointed = hit(&self.slots[index], cursor.x - widget.left).map(|h| h.action);
            if self.opens_on_hover(index, pointed) && self.popup.is_none() && self.drag.is_none() && inside(self.slots[index].hwnd) {
                self.open_popup(index, index, false);
                return;
            }
        }
        if let Some(popup) = self.popup.as_mut().filter(|p| !p.pinned) {
            if inside(popup.hwnd) || self.slots.get(popup.slot).is_some_and(|slot| inside(slot.hwnd)) {
                popup.away = 0;
                return;
            }
            popup.away += 1;
            if popup.away < 2 {
                return;
            }
            self.close_popup();
        }
        let _ = unsafe { KillTimer(self.main, HOVER) };
    }

    fn opens_on_hover(&self, index: usize, action: Option<u32>) -> bool {
        action.is_some_and(|action| self.modules[index].popup_on_hover(action, &self.cfg))
    }

    fn slot_of(&self, hwnd: HWND) -> Option<usize> {
        self.slots.iter().position(|s| s.hwnd == hwnd)
    }

    fn set_hover(&mut self, index: usize, x: Option<i32>) {
        let slot = &self.slots[index];
        let hover = x.and_then(|x| hit(slot, x)).map(|h| h.action);
        self.light_up(index, hover);
    }

    fn press(&mut self, hwnd: HWND, x: i32) {
        if let Some(slot) = self.slot_of(hwnd) {
            unsafe { SetCapture(hwnd) };
            self.drag = Some(Drag { slot, grip: x, moved: false });
        }
    }

    fn mouse_move(&mut self, hwnd: HWND, x: i32) {
        let Some(index) = self.slot_of(hwnd) else { return };
        let threshold = self.theme.whole_px(DRAG_START);
        let (Some(drag), Some(bar), Some(spot)) = (&mut self.drag, self.bar, self.slots[index].spot) else {
            self.set_hover(index, Some(x));
            let wanted = self.opens_on_hover(index, self.slots[index].hover);
            if wanted && self.waiting != Some(index) && self.popup.is_none() {
                self.waiting = Some(index);
                unsafe { SetTimer(self.main, HOVER, HOVER_MS, None) };
            }
            return;
        };
        drag.moved |= (x - drag.grip).abs() > threshold;
        if drag.moved {
            let end = (bar.space.right.1 - spot.width).max(0);
            let x = (spot.x + x - drag.grip).clamp(0, end);
            self.show(index, Some(Spot { x, ..spot }));
            // Laci menyala saat modul yang digeser akan masuk ke dalamnya.
            let spots: Vec<_> = self.slots.iter().map(|s| s.spot).collect();
            let over = self.with_lineup(bar.space, |line| line.over_drawer(&spots, index));
            if let Some(drawer) = self.modules.iter().position(|m| m.id() == DRAWER) {
                self.light_up(drawer, over.map(|_| 0));
            }
        }
    }

    fn light_up(&mut self, index: usize, hover: Option<u32>) {
        if self.slots[index].hover != hover {
            self.slots[index].hover = hover;
            self.slots[index].dirty = true;
            self.show(index, self.slots[index].spot);
        }
    }

    /// Mengakhiri klik atau geser.
    fn release(&mut self, x: i32) {
        let Some(drag) = self.drag.take() else { return };
        let _ = unsafe { ReleaseCapture() };
        if drag.moved {
            self.drop_module(drag.slot);
            return;
        }
        let slot = &self.slots[drag.slot];
        let Some(hit) = hit(slot, x) else { return };
        let clicked = self.modules[drag.slot].click(hit.action, &self.cfg);
        self.waiting = None;
        match clicked {
            Clicked::OpenSettings => platform::open_settings(self.modules[drag.slot].id()),
            Clicked::OpenPopup => {
                let shown = self.popup.as_ref().filter(|p| p.slot == drag.slot).map(|p| p.pinned);
                let just_closed =
                    self.closed.is_some_and(|(slot, at)| slot == drag.slot && at.elapsed().as_millis() < 400);
                match shown {
                    Some(true) => self.close_popup(),
                    // Sudah terbuka karena ditunjuk mouse, jadi cukup ditahan.
                    Some(false) => self.pin_popup(),
                    None if just_closed => {}
                    None => self.open_popup(drag.slot, drag.slot, true),
                }
                self.closed = None;
            }
            Clicked::Done => {}
        }
        self.refresh();
    }

    fn drop_module(&mut self, index: usize) {
        let Some(bar) = self.bar else { return };
        let spots: Vec<_> = self.slots.iter().map(|s| s.spot).collect();
        let mut cfg = self.cfg.clone();
        self.with_lineup(bar.space, |line| line.drop_at(&mut cfg, &spots, index));
        self.cfg = cfg;
        self.save_config();
        self.refresh();
    }

    /// Ctrl+gulir di atas modul mengubah ukurannya.
    fn resize(&mut self, hwnd: HWND, steps: i32) {
        let Some(index) = self.slot_of(hwnd) else { return };
        let id = self.modules[index].id();
        let display = self.cfg.display(id);
        let zoom = (display.zoom as i32 + 5 * steps).clamp(*ZOOM.start() as i32, *ZOOM.end() as i32) as u32;
        if zoom != display.zoom {
            self.cfg.set_display(id, Display { zoom, ..display });
            self.save_config();
            self.refresh();
        }
    }

    /// Membuka menu untuk `module` di atas modul `slot`, atau menu umum di dekat ikon tray.
    fn open_menu(&mut self, slot: usize, module: Option<usize>) {
        self.waiting = None;
        self.open_panel(slot, Box::new(MenuPanel::new(module)), true);
    }

    fn run(&mut self, command: Command) {
        let before = self.cfg.clone();
        match command {
            Command::Module(index, id) => self.modules[index].menu_click(id, &mut self.cfg),
            Command::Toggle(id) => self.cfg.toggle(id),
            Command::Mode(id, mode) => self.cfg.set_display(id, Display { mode, ..self.cfg.display(id) }),
            Command::Zoom(id, zoom) => self.cfg.set_display(id, Display { zoom, ..self.cfg.display(id) }),
            Command::Drawer(id) => self.cfg.set_in_drawer(id, !self.cfg.in_drawer(id)),
            Command::ResetPositions => self.cfg.positions = Config::default_positions(),
            Command::Autostart => {
                let exe = std::env::current_exe().ok().filter(|_| !platform::autostart_enabled());
                platform::set_autostart(exe.as_deref());
            }
            // Proses terpisah, karena pemasangan menutup proses ini.
            Command::Install => {
                if let Ok(exe) = std::env::current_exe() {
                    let _ = std::process::Command::new(exe).arg("--install").spawn();
                }
            }
            Command::Settings(page) => platform::open_settings(page),
            Command::ShowUpdate => self.show_update(),
            Command::Update => update::apply(),
            Command::SkipUpdate => {
                self.cfg.updates.skipped = update::stage().release().map(|r| r.version.clone()).unwrap_or_default();
            }
            Command::Quit => unsafe { PostQuitMessage(0) },
        }
        if self.cfg != before {
            self.save_config();
        }
        self.update();
    }
}

fn rect_of(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
    rect
}

fn cursor() -> POINT {
    #[cfg(debug_assertions)]
    if let Some((x, y)) = *test_input::CURSOR.lock().unwrap() {
        return POINT { x, y };
    }
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

/// Posisi mouse buatan untuk uji otomatis, supaya mouse pengguna tidak perlu digerakkan.
#[cfg(debug_assertions)]
mod test_input {
    use std::sync::Mutex;

    pub const WM_TEST: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 11;
    pub static CURSOR: Mutex<Option<(i32, i32)>> = Mutex::new(None);
}

fn hit(slot: &Slot, x: i32) -> Option<Hit> {
    slot.hits.iter().find(|h| (h.left..h.right).contains(&x)).copied()
}

fn config_warning(owner: HWND, error: &str) {
    platform::notify(owner, "config.toml tidak bisa dibaca", error, false);
}

extern "system" fn widget_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let x: i32 = (lparam.0 as i16).into();
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            with_app(|app| app.mouse_move(hwnd, x));
        }
        WM_MOUSELEAVE => {
            with_app(|app| app.slot_of(hwnd).map(|slot| app.set_hover(slot, None)));
        }
        WM_LBUTTONDOWN => {
            with_app(|app| app.press(hwnd, x));
        }
        WM_LBUTTONUP => {
            with_app(|app| app.release(x));
        }
        // Bit 3 di `wparam` berarti Ctrl sedang ditekan.
        WM_MOUSEWHEEL if wparam.0 & 8 != 0 => {
            let notches = i32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as i32;
            with_app(|app| app.resize(hwnd, notches));
        }
        // Dikirim juga oleh `ReleaseCapture` kita sendiri, tapi saat itu `App` sedang dipinjam.
        WM_CAPTURECHANGED => {
            with_app(|app| app.drag = None);
        }
        WM_RBUTTONUP => {
            with_app(|app| app.slot_of(hwnd).map(|slot| app.open_menu(slot, Some(slot))));
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

extern "system" fn popup_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16));
    let edit = |change: &dyn Fn(&mut Popup)| {
        with_app(|app| {
            if let Some(popup) = &mut app.popup {
                change(popup);
            }
            app.respond(Response::Stay);
        });
    };
    match msg {
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut track) };
            with_app(|app| {
                if app.popup.as_mut().is_some_and(|p| p.mouse_move(x, y)) {
                    app.show_popup();
                }
            });
        }
        WM_MOUSELEAVE => {
            with_app(|app| {
                if app.popup.as_mut().is_some_and(|p| p.mouse_move(-1, -1)) {
                    app.show_popup();
                }
            });
        }
        WM_LBUTTONDOWN => {
            with_app(|app| {
                let Some(popup) = &mut app.popup else { return };
                popup.pinned = true;
                let response = popup.click(x, y);
                app.respond(response);
                // Yang ada di bawah mouse bisa berbeda setelah daftar berubah.
                if app.popup.as_mut().is_some_and(|p| p.mouse_move(x, y)) {
                    app.show_popup();
                }
            });
        }
        WM_RBUTTONUP => {
            with_app(|app| {
                let popup = app.popup.as_ref()?;
                let (slot, module) = (popup.slot, popup.module_at(x, y)?);
                app.open_menu(slot, Some(module));
                Some(())
            });
        }
        WM_MOUSEWHEEL => {
            let notches = f32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as f32;
            with_app(|app| {
                let step = app.theme.px(48.0);
                if let Some(popup) = &mut app.popup {
                    popup.scroll(-notches * step);
                }
                app.show_popup();
            });
        }
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            let key = match key {
                k if k == VK_ESCAPE.0 => {
                    with_app(|app| app.respond(Response::Close));
                    return LRESULT(0);
                }
                k if k == VK_RETURN.0 => Key::Enter,
                k if k == VK_LEFT.0 => Key::Left,
                k if k == VK_RIGHT.0 => Key::Right,
                k if k == VK_HOME.0 => Key::Home,
                k if k == VK_END.0 => Key::End,
                k if k == VK_DELETE.0 => Key::Delete,
                _ => return LRESULT(0),
            };
            edit(&|popup| popup.key(key));
        }
        WM_CHAR => {
            // Enter dan Esc sudah ditangani di atas. Ctrl+Enter mengirim karakter 10.
            let unit = wparam.0 as u16;
            let control = unsafe { GetKeyState(VK_CONTROL.0.into()) } < 0;
            if !matches!(unit, 10 | 13 | 27) && (unit >= 32 || unit == 8 || control) {
                edit(&|popup| popup.typed(unit));
            }
        }
        WM_ACTIVATE if wparam.0 & 0xFFFF != WA_INACTIVE as usize => {
            with_app(|app| {
                if let Some(popup) = app.popup.as_mut().filter(|p| p.hwnd == hwnd) {
                    popup.focused = true;
                }
            });
        }
        WM_ACTIVATE => {
            with_app(|app| {
                if app.popup.as_ref().is_some_and(|p| p.hwnd == hwnd) {
                    app.close_popup();
                }
            });
        }
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

extern "system" fn main_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            with_app(|app| match wparam.0 {
                FRAME => app.next_frame(),
                HOVER => app.hover_timer(),
                MOTION => app.popup_frame(),
                _ => app.tick(),
            });
        }
        platform::WM_RELOAD => {
            with_app(|app| {
                app.reload_config();
                app.update();
            });
        }
        platform::WM_WAKE => {
            with_app(App::update);
        }
        platform::WM_OPENED_AGAIN => {
            platform::notify(hwnd, "Sekilas sudah berjalan", "Klik kanan modul di taskbar untuk mengaturnya.", false);
        }
        #[cfg(debug_assertions)]
        test_input::WM_TEST => *test_input::CURSOR.lock().unwrap() = Some((wparam.0 as i32, lparam.0 as i32)),
        WM_CLOSE => unsafe { PostQuitMessage(0) },
        platform::WM_TRAY => {
            let event = lparam.0 as u32;
            if matches!(event, WM_RBUTTONUP | WM_LBUTTONUP | NIN_BALLOONUSERCLICK) {
                with_app(|app| {
                    let at = cursor();
                    app.tray = RECT { left: at.x, right: at.x, top: at.y, bottom: at.y };
                    if event != NIN_BALLOONUSERCLICK {
                        app.open_menu(TRAY, None);
                    } else if app.offering {
                        app.show_update();
                    }
                });
            }
        }
        _ if TASKBAR_CREATED.get() == Some(&msg) => platform::add_tray_icon(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

fn register(class: PCWSTR, proc: WNDPROC) -> Result<()> {
    unsafe {
        let info = WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&info) == 0 { Err(windows::core::Error::from_win32()) } else { Ok(()) }
    }
}

fn create_window(class: PCWSTR, ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, parent: HWND) -> Result<HWND> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        CreateWindowExW(ex, class, w!("Sekilas"), style, 0, 0, 0, 0, parent, None, module, None)
    }
}

fn create_widget(taskbar: HWND) -> Result<HWND> {
    let ex = WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
    create_window(WIDGET_CLASS, ex, WS_CHILD | WS_CLIPSIBLINGS, taskbar)
}

/// Menjalankan widget sampai pengguna memilih "Keluar" atau mematikannya di pengaturan.
pub fn run(just_installed: bool) -> Result<()> {
    if Config::load().is_ok_and(|cfg| !cfg.enabled) {
        return Ok(());
    }
    unsafe {
        let _mutex = CreateMutexW(None, true, w!("Local\\SekilasSingleInstance"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(running) = FindWindowW(MAIN_CLASS, None) {
                let _ = PostMessageW(running, platform::WM_OPENED_AGAIN, WPARAM(0), LPARAM(0));
            }
            return Ok(());
        }
        register(MAIN_CLASS, Some(main_proc))?;
        register(WIDGET_CLASS, Some(widget_proc))?;
        register(POPUP_CLASS, Some(popup_proc))?;
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));

        // Harus window biasa yang tersembunyi: window message-only tidak menerima siaran Explorer.
        let main = create_window(MAIN_CLASS, WS_EX_TOOLWINDOW, WS_POPUP, HWND::default())?;
        platform::set_main_window(main);
        platform::add_tray_icon(main);
        if just_installed {
            platform::notify(main, &format!("Sekilas {} sudah terpasang", update::VERSION), "Buka kapan saja dari Start atau pencarian Windows.", false);
        }
        update::clean_up();
        taskbar::watch_buttons();
        let app = App::new(main);
        APP.with(|slot| *slot.borrow_mut() = app);
        SetTimer(main, TICK, TICK_MS, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        platform::remove_tray_icon(main);
        if let Some(mut app) = APP.with(|slot| slot.borrow_mut().take()) {
            app.close_popup();
            for slot in app.slots.iter().filter(|s| !s.hwnd.is_invalid()) {
                let _ = DestroyWindow(slot.hwnd);
            }
        }
    }
    Ok(())
}
