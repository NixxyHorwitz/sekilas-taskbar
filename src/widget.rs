//! Mesin widget: menempelkan modul ke taskbar Windows 11.
//!
//! Tiap modul punya window kecil sendiri yang menjadi anak taskbar milik Explorer.
//! Akibatnya antrean input keduanya tersambung: kalau thread UI ini macet, taskbar ikut
//! macet. Karena itu semua pekerjaan lambat ada di thread lain (lihat `modules`).

use crate::canvas::Canvas;
use crate::clips::Job;
use crate::config::{Config, Display, ZOOM};
use crate::layout::{Space, Spot};
use crate::lineup::Lineup;
use crate::modules::{self, Clicked, Element, Module, clipboard, shelf, smart};
use crate::popup::menu::{Command, MenuPanel};
use crate::popup::update::UpdatePanel;
use crate::popup::{Key, Panel, Popup, Response};
use crate::render::{Fold, Hit, Icon, TARGET, Theme, Widths};
use crate::shelf::catch::{self, Catcher, Event};
use crate::shelf::{Item, throw};
use crate::taskbar::{self, Taskbar};
use crate::paint::Coat;
use crate::platform;
use crate::touch::Touch;
use crate::update;
use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL,
    VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LBUTTON, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP,
};
use windows::Win32::UI::Shell::NIN_BALLOONUSERCLICK;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, Result, w};

/// Build uji memakai nama lain, jadi bisa berjalan tanpa mengganggu Sekilas yang terpasang.
const TEST: bool = cfg!(debug_assertions);
pub const MAIN_CLASS: PCWSTR = if TEST { w!("SekilasMainUji") } else { w!("SekilasMain") };
const WIDGET_CLASS: PCWSTR = if TEST { w!("SekilasWidgetUji") } else { w!("SekilasWidget") };
const POPUP_CLASS: PCWSTR = if TEST { w!("SekilasPopupUji") } else { w!("SekilasPopup") };
const INSTANCE: PCWSTR = if TEST { w!("Local\\SekilasUji") } else { w!("Local\\SekilasSingleInstance") };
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
const HOLD: usize = 5;
const FOLD: usize = 6;
const TOUCH: usize = 7;
/// Lama satu kartu jam lipat jatuh.
const FOLD_TIME: Duration = Duration::from_millis(380);
/// Lama modul ditahan di atas modul lain sebelum keduanya digabung.
const HOLD_MS: u32 = 450;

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
    /// Jendela yang dipakai sebelum pop-up dibuka, tempat salinan akan ditempel.
    before: HWND,
    /// Modul yang sedang ditunjuk mouse dan akan dibuka pop-upnya.
    waiting: Option<usize>,
    /// Kapan mencari versi baru lagi.
    next_check: Instant,
    /// Versi yang sudah diberitahukan sejak widget menyala.
    announced: String,
    /// Isi notifikasi terakhir, yang dibuka kalau notifikasinya diklik.
    topic: Topic,
    /// Tempat ikon tray, untuk menempatkan menu umum.
    tray: RECT,
    /// Waktu gambar animasi terakhir dan jedanya. Kosong berarti timernya mati.
    frame: Option<(Instant, u32)>,
    fullscreen: bool,
}

/// Modul yang ikonnya bergerak, yaitu cuaca dan kipas. Isinya yang diam disimpan, jadi tiap gerakan cukup
/// mengganti kotak ikonnya.
struct Live {
    canvas: Canvas,
    icon: Icon,
    /// Yang ada di belakang ikonnya.
    below: Vec<u32>,
}

impl Live {
    /// Mengembalikan bagian yang berubah.
    fn step(&mut self, theme: &Theme, coat: &Coat) -> RECT {
        let area = self.canvas.paste(self.icon.a, &self.below);
        coat.wear(theme, &mut self.canvas);
        theme.draw_icon(&mut self.canvas, &self.icon);
        Coat::default().wear(theme, &mut self.canvas);
        area
    }
}

/// Menyerahkan gambar modul ke Windows. Kalau `dirty` ada, hanya bagian itu yang berubah.
fn send(hwnd: HWND, canvas: &Canvas, dirty: Option<&RECT>) {
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    let (size, origin) = (canvas.size(), POINT::default());
    let info = UPDATELAYEREDWINDOWINFO {
        cbSize: size_of::<UPDATELAYEREDWINDOWINFO>() as u32,
        psize: &size,
        hdcSrc: canvas.dc(),
        pptSrc: &origin,
        pblend: &blend,
        dwFlags: ULW_ALPHA,
        prcDirty: dirty.map_or(std::ptr::null(), |r| r),
        ..Default::default()
    };
    let _ = unsafe { UpdateLayeredWindowIndirect(hwnd, &info) };
}

/// Window milik satu modul beserta apa yang sedang ditampilkannya.
#[derive(Default)]
struct Slot {
    hwnd: HWND,
    /// Semua tingkat tampilan yang boleh dipakai, dari yang paling rinci, beserta lebarnya.
    levels: Vec<Vec<Element>>,
    widths: Vec<Widths>,
    zoom: f32,
    coat: Coat,
    /// Kapan gerakannya terakhir digambar.
    moved: Option<Instant>,
    live: Option<Live>,
    spot: Option<Spot>,
    hits: Vec<Hit>,
    /// Aksi yang sedang ditunjuk mouse.
    hover: Option<u32>,
    touch: Touch,
    dirty: bool,
    /// Jendelanya sedang menerima yang diseret ke rak.
    catches: bool,
    /// Kartu jam lipat sebelum berganti, dan kapan mulai jatuh.
    fold: Option<(Vec<String>, Instant)>,
    /// Berapa kali digambar, untuk mencari yang boros.
    #[cfg(debug_assertions)]
    paints: u32,
}

#[cfg(debug_assertions)]
impl App {
    fn dump(&self) {
        use std::fmt::Write;
        let mut text = String::new();
        for (slot, module) in self.slots.iter().zip(&self.modules) {
            let Some(spot) = slot.spot else { continue };
            let level = slot.levels.len() - spot.level;
            let _ = writeln!(text, "modul {} {} {} {} {level} {:?}", module.id(), slot.hwnd.0 as isize, spot.x, spot.width, spot.side);
            let _ = writeln!(text, "gambar {} {}", module.id(), slot.paints);
            for hit in &slot.hits {
                let _ = writeln!(text, "tombol {} {} {} {}", module.id(), hit.action, hit.left, hit.right);
            }
        }
        if let Some(popup) = &self.popup {
            let _ = writeln!(text, "popup {} {}", self.modules.get(popup.slot).map_or("menu", |m| m.id()), popup.hwnd.0 as isize);
            for (a, action) in popup.hits() {
                let _ = writeln!(text, "bagian {action} {:.0} {:.0}", a.x + a.w / 2.0, a.y + a.h / 2.0);
            }
        }
        let _ = std::fs::write(crate::config::data_file("uji.txt"), text);
    }
}

impl Slot {
    /// Yang sedang terlihat di taskbar.
    fn elements(&self) -> &[Element] {
        self.spot.and_then(|spot| self.levels.get(spot.level)).map_or(&[], Vec::as_slice)
    }

    fn pace(&self) -> Option<u32> {
        self.elements().iter().filter_map(Element::pace).min()
    }
}

/// Apa yang dibicarakan sebuah notifikasi.
#[derive(Clone, Copy, PartialEq)]
enum Topic {
    Nothing,
    Update,
    /// Modul dengan indeks ini.
    Module(usize),
}

struct Drag {
    slot: usize,
    /// Titik di dalam widget yang dipegang mouse.
    grip: i32,
    moved: bool,
    /// Modul yang sedang ditindih.
    over: Option<usize>,
    /// Modul yang menyala karena akan digabung kalau dilepas sekarang.
    target: Option<usize>,
}

impl App {
    fn new(main: HWND) -> Option<Self> {
        let cfg = Config::load().unwrap_or_else(|error| {
            config_warning(main, &error);
            Config::default()
        });
        let modules = modules::all(&cfg);
        let light = platform::taskbar_is_light();
        platform::look_for_power(&cfg.saver);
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
            before: HWND::default(),
            waiting: None,
            next_check: Instant::now() + FIRST_CHECK,
            announced: String::new(),
            topic: Topic::Nothing,
            tray: RECT::default(),
            frame: None,
            fullscreen: false,
        })
    }

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % SLOW_EVERY == 0 {
            self.light = platform::taskbar_is_light();
            self.fullscreen = platform::look_for_cover();
            platform::look_for_power(&self.cfg.saver);
            self.reload_config();
            self.look_for_update();
        }
        if let Some(popup) = &mut self.popup {
            // Jaga-jaga kalau pemberitahuan pindah window terlewat.
            if popup.focused && unsafe { GetForegroundWindow() } != popup.hwnd {
                if popup.sticky() || throw::is_throwing() {
                    popup.focused = false;
                } else {
                    self.close_popup();
                }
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
                self.topic = Topic::Update;
            }
        }
    }

    /// Membuka hal yang dibicarakan notifikasi terakhir.
    fn show_topic(&mut self) {
        match self.topic {
            Topic::Nothing => {}
            Topic::Update => self.show_update(),
            Topic::Module(index) => {
                let on_bar = self.slots[index].spot.is_some();
                self.open_popup(if on_bar { index } else { TRAY }, index, true);
                if let Some(popup) = &mut self.popup {
                    popup.invited = true;
                }
            }
        }
    }

    /// Ada yang diseret di atas rak, baik di taskbar maupun di pop-upnya.
    fn catch(&mut self, hwnd: HWND, event: Event) {
        let Some(owner) = self.modules.iter().position(|m| m.id() == shelf::ID) else { return };
        let Some(shelf) = self.modules[owner].shelf().cloned() else { return };
        match event {
            Event::Enter => {
                shelf.open();
                shelf.change(|rack| rack.over = true);
                if let Some(slot) = self.slot_of(hwnd)
                    && !self.popup.as_ref().is_some_and(Popup::catches)
                {
                    self.open_popup(slot, owner, false);
                }
            }
            Event::Leave => shelf.change(|rack| rack.over = false),
            Event::Drop(found) => {
                shelf.change(|rack| rack.over = false);
                shelf.take(found, &self.cfg);
            }
        }
        self.update();
    }

    /// Isi rak selesai dilempar.
    fn thrown(&mut self, items: &[Item], accepted: bool) {
        if accepted && self.cfg.shelf.remove_after
            && let Some(shelf) = self.modules.iter().find_map(|m| m.shelf())
        {
            shelf.send(crate::shelf::Job::Remove(items.iter().map(|i| i.id).collect()));
        }
        // Mouse-nya sekarang ada di aplikasi lain.
        if self.popup.as_mut().is_some_and(|p| p.mouse_move(-1, -1)) {
            self.show_popup();
        }
    }

    fn to_recorder(&self, job: Job) {
        if let Some(recorder) = self.modules.iter().find_map(|m| m.clips()) {
            recorder.send(job);
        }
    }

    fn shortcut(&mut self, id: usize) {
        if id == clipboard::PASTE_LAST {
            let target = unsafe { GetForegroundWindow() }.0 as isize;
            self.to_recorder(Job::Paste { hash: None, target });
            return;
        }
        let Some(index) = self.modules.iter().position(|m| m.id() == clipboard::ID) else { return };
        let slot = if self.slots[index].spot.is_some() { index } else { TRAY };
        if slot == TRAY {
            let at = cursor();
            self.tray = RECT { left: at.x, right: at.x, top: at.y, bottom: at.y };
        }
        // Shortcut yang sama menutupnya lagi.
        if self.popup.as_ref().is_some_and(|p| p.keyed) {
            return self.close_popup();
        }
        self.open_popup(slot, index, true);
        if let Some(popup) = &mut self.popup {
            (popup.keyed, popup.invited) = (true, true);
        }
    }

    fn show_update(&mut self) {
        self.open_panel(TRAY, None, Box::new(UpdatePanel::default()), true);
    }

    fn update(&mut self) {
        for (index, module) in self.modules.iter_mut().enumerate() {
            if let Some(notice) = module.tick(&self.cfg) {
                self.topic = Topic::Module(index);
                platform::notify(self.main, &notice.title, &notice.body, notice.silent);
            }
        }
        smart::weigh(&mut self.modules, &self.cfg);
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
            let (turn, beat, clock) = (self.theme.turn, self.theme.beat, self.theme.clock);
            self.theme = Theme::new(bar.dpi, self.light);
            (self.theme.turn, self.theme.beat, self.theme.clock) = (turn, beat, clock);
        }
        self.bar = Some(bar);

        for (index, slot) in self.slots.iter_mut().enumerate() {
            let levels = modules::levels(&self.modules, index, &self.cfg);
            let zoom = self.cfg.display(self.modules[index].id()).scale();
            if new_theme || zoom != slot.zoom || levels != slot.levels {
                slot.widths = levels.iter().map(|elements| self.theme.widths(elements, zoom)).collect();
                let level = slot.spot.map_or(0, |s| s.level);
                let cards = |levels: &[Vec<Element>]| levels.get(level)?.iter().find_map(Element::cards);
                if let (Some(old), Some(new), Some(_), false) = (cards(&slot.levels), cards(&levels), slot.spot, new_theme)
                    && old.len() == new.len()
                    && old != new
                    && !self.fullscreen
                    && platform::animations()
                    && !platform::still()
                {
                    slot.fold = Some((old, Instant::now()));
                    unsafe { SetTimer(self.main, FOLD, MOTION_MS, None) };
                }
                slot.dirty |= new_theme || zoom != slot.zoom || levels.get(level) != slot.levels.get(level);
                (slot.levels, slot.zoom) = (levels, zoom);
            }
            let coat = Coat::of(&self.cfg, self.modules[smart::owner(&self.modules, index)].id());
            slot.dirty |= new_bar || coat != slot.coat;
            slot.coat = coat;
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
        let pace = if self.fullscreen || platform::still() { None } else { self.pace() };
        if pace == self.frame.map(|f| f.1) {
            return;
        }
        unsafe {
            match pace {
                Some(pace) => {
                    SetTimer(self.main, FRAME, pace, None);
                }
                None => {
                    let _ = KillTimer(self.main, FRAME);
                }
            }
        }
        self.frame = pace.map(|pace| (Instant::now(), pace));
    }

    /// Jeda gambar yang paling rapat di antara semua yang bergerak dan terlihat.
    fn pace(&self) -> Option<u32> {
        let shown = self.slots.iter().filter_map(Slot::pace);
        shown.chain(self.popup.as_ref().and_then(Popup::pace)).min()
    }

    /// Putaran kipas yang sedang terlihat, di taskbar atau di dalam laci.
    fn spin(&self) -> Option<f32> {
        let shown = self.slots.iter().flat_map(Slot::elements).find_map(Element::spin);
        shown.or_else(|| self.popup.as_ref()?.spin())
    }

    /// Satu gambar berikutnya untuk kartu yang sedang jatuh. Timernya mati begitu semuanya mendarat.
    fn fold_frame(&mut self) {
        for index in 0..self.slots.len() {
            let slot = &mut self.slots[index];
            let Some((_, start)) = &slot.fold else { continue };
            if start.elapsed() >= FOLD_TIME {
                slot.fold = None;
            }
            slot.dirty = true;
            self.show(index, self.slots[index].spot);
        }
        if self.slots.iter().all(|s| s.fold.is_none()) {
            let _ = unsafe { KillTimer(self.main, FOLD) };
        }
    }

    /// Satu gambar berikutnya untuk tombol yang menyala atau tertekan.
    fn touch_frame(&mut self) {
        let now = Instant::now();
        let mut moving = false;
        for index in 0..self.slots.len() {
            let slot = &mut self.slots[index];
            if slot.touch.now(now).is_some() {
                moving |= slot.touch.moving(now);
                slot.touch.settle(now);
                slot.dirty = true;
                self.show(index, self.slots[index].spot);
            }
        }
        if !moving {
            let _ = unsafe { KillTimer(self.main, TOUCH) };
        }
    }

    /// Melepas tombol yang sedang ditekan di modul `index`.
    fn let_go(&mut self, index: usize) {
        if self.slots[index].touch.release(Instant::now()) {
            unsafe { SetTimer(self.main, TOUCH, MOTION_MS, None) };
        }
    }

    fn next_frame(&mut self) {
        let speed = self.spin().unwrap_or(0.0);
        let Some((last, _)) = &mut self.frame else { return };
        let now = Instant::now();
        let elapsed = now.duration_since(std::mem::replace(last, now)).as_secs_f32().min(0.2);
        self.theme.turn = (self.theme.turn + speed * elapsed).fract();
        self.theme.beat = (self.theme.beat + 5.0 * elapsed) % 1000.0;
        self.theme.clock = (self.theme.clock + elapsed) % 3600.0;
        for index in 0..self.slots.len() {
            let slot = &mut self.slots[index];
            // Yang pelan tidak ikut irama yang paling cepat.
            let due = |pace| slot.moved.is_none_or(|last| now.duration_since(last).as_millis() as u32 + 10 >= pace);
            if !slot.pace().is_some_and(due) {
                continue;
            }
            slot.moved = Some(now);
            match &mut slot.live {
                Some(live) if !slot.dirty => {
                    let area = live.step(&self.theme, &slot.coat);
                    send(slot.hwnd, &live.canvas, Some(&area));
                }
                _ => {
                    slot.dirty = true;
                    self.show(index, self.slots[index].spot);
                }
            }
        }
        if let Some(popup) = self.popup.as_mut().filter(|p| p.pace().is_some() && !p.opening())
            && !popup.step(&self.theme)
        {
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
        let id = self.modules[index].id();
        let holder = self.cfg.container(shelf::ID);
        let catches = id == shelf::ID || holder == Some(id) || id == smart::ID && self.cfg.runs(shelf::ID);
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
                slot.catches = false;
            }
            if slot.catches != catches {
                slot.catches = catches && Catcher::attach(slot.hwnd, caught);
                if !catches {
                    catch::release(slot.hwnd);
                }
            }
            let resized = slot.spot.is_none_or(|old| old.width != spot.width || old.level != spot.level);
            if slot.dirty || resized {
                let size = (spot.width, bar.height);
                let moving: Vec<&Element> = slot.levels[spot.level].iter().filter(|e| e.pace().is_some()).collect();
                let moves = matches!(moving[..], [Element::Weather { .. } | Element::Fan { .. }]);
                let mut own = if moves { slot.live.take().map(|l| l.canvas).or_else(|| Canvas::new(8, 8)) } else { None };
                slot.live = None;
                self.theme.held.set(own.is_some().then(Icon::default));
                let canvas = own.as_mut().unwrap_or(&mut self.canvas);
                self.theme.fold = slot.fold.as_ref().map(|(old, start)| {
                    let time = (start.elapsed().as_secs_f32() / FOLD_TIME.as_secs_f32()).min(1.0);
                    // Seperti benda jatuh: pelan di awal, makin cepat ke bawah.
                    Fold { old: old.clone(), progress: time.powf(1.5) }
                });
                self.theme.touch.set(slot.touch.now(Instant::now()));
                slot.coat.wear(&self.theme, canvas);
                let hits = self.theme.paint(canvas, &slot.levels[spot.level], size, slot.zoom, slot.hover);
                self.theme.fold = None;
                self.theme.touch.set(None);
                Coat::default().wear(&self.theme, canvas);
                let held = self.theme.held.take();
                let Some(hits) = hits else { return };
                if let (Some(mut canvas), Some(icon)) = (own, held) {
                    let below = canvas.copy(icon.a);
                    let live = slot.live.insert(Live { canvas, icon, below });
                    live.step(&self.theme, &slot.coat);
                    send(slot.hwnd, &live.canvas, None);
                } else {
                    send(slot.hwnd, &self.canvas, None);
                }
                #[cfg(debug_assertions)]
                {
                    slot.paints += 1;
                }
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
            Some(panel) => self.open_panel(slot, Some(self.modules[owner].id()), panel, pinned),
            None => self.close_popup(),
        }
    }

    fn open_panel(&mut self, slot: usize, owner: Option<&'static str>, panel: Box<dyn Panel>, pinned: bool) {
        let front = unsafe { GetForegroundWindow() };
        if self.popup.as_ref().is_none_or(|p| p.hwnd != front) {
            self.before = front;
        }
        self.close_popup();
        let ex = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let Ok(hwnd) = create_window(POPUP_CLASS, ex, WS_POPUP, HWND::default()) else { return };
        self.popup = Popup::new(hwnd, slot, pinned, panel);
        if let Some(popup) = &mut self.popup {
            popup.owner = owner;
            popup.refresh(&self.modules, &self.cfg);
        }
        if self.popup.as_ref().is_some_and(Popup::catches) {
            Catcher::attach(hwnd, caught);
        }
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
            popup.pin(GetForegroundWindow() == popup.hwnd);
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
            if popup.catches() {
                catch::release(popup.hwnd);
            }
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
            Response::Paste(hash) => {
                // Selagi pop-up masih di depan. Setelah tertutup, Windows menolak permintaan ini.
                let _ = unsafe { SetForegroundWindow(self.before) };
                self.close_popup();
                self.to_recorder(Job::Paste { hash: Some(hash), target: self.before.0 as isize });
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
                self.open_popup(index, smart::owner(&self.modules, index), false);
                return;
            }
        }
        if let Some(popup) = self.popup.as_mut().filter(|p| !p.pinned) {
            if inside(popup.hwnd) || self.slots.get(popup.slot).is_some_and(|slot| inside(slot.hwnd)) {
                (popup.away, popup.invited) = (0, false);
                return;
            }
            if popup.expecting() {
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
        action.is_some_and(|action| self.modules[smart::owner(&self.modules, index)].popup_on_hover(action, &self.cfg))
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
            // Saat diuji, mouse asli pengguna tidak boleh ikut menggeser.
            #[cfg(debug_assertions)]
            let real = test_input::CURSOR.lock().unwrap().is_none();
            #[cfg(not(debug_assertions))]
            let real = true;
            if real {
                unsafe { SetCapture(hwnd) };
            }
            self.set_hover(slot, Some(x));
            if self.slots[slot].hover.is_some_and(|action| Element::is_key(self.slots[slot].elements(), action)) {
                self.slots[slot].touch.press(Instant::now());
                unsafe { SetTimer(self.main, TOUCH, MOTION_MS, None) };
            }
            self.drag = Some(Drag { slot, grip: x, moved: false, over: None, target: None });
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
        let grip = drag.grip;
        if drag.moved {
            self.let_go(index);
            let end = (bar.space.right.1 - spot.width).max(0);
            let x = (spot.x + x - grip).clamp(0, end);
            self.show(index, Some(Spot { x, ..spot }));
            // Laci langsung menyala saat ditindih. Modul lain baru menyala setelah ditahan sebentar,
            // supaya menggeser melewatinya tidak dianggap ingin menggabung.
            let spots: Vec<_> = self.slots.iter().map(|s| s.spot).collect();
            let (over, container) =
                self.with_lineup(bar.space, |line| (line.under(&spots, index), line.over_container(&spots, index)));
            let Some(drag) = &mut self.drag else { return };
            if drag.over != over {
                drag.over = over;
                unsafe {
                    if over.is_some() && container.is_none() {
                        SetTimer(self.main, HOLD, HOLD_MS, None);
                    } else {
                        let _ = KillTimer(self.main, HOLD);
                    }
                }
                self.aim(container);
            }
        }
    }

    /// Modul yang digeser sudah cukup lama ditahan di atas modul lain.
    fn held(&mut self) {
        let _ = unsafe { KillTimer(self.main, HOLD) };
        if let Some(over) = self.drag.as_ref().and_then(|d| d.over) {
            self.aim(Some(over));
        }
    }

    /// Menyalakan modul tujuan penggabungan, dan memadamkan yang sebelumnya.
    fn aim(&mut self, target: Option<usize>) {
        let Some(drag) = &mut self.drag else { return };
        let old = std::mem::replace(&mut drag.target, target);
        if old != target {
            if let Some(old) = old {
                self.light_up(old, None);
            }
            if let Some(target) = target {
                self.light_up(target, Some(TARGET));
            }
        }
    }

    fn light_up(&mut self, index: usize, hover: Option<u32>) {
        if self.slots[index].hover != hover {
            let slot = &mut self.slots[index];
            let key = hover.filter(|&action| Element::is_key(slot.elements(), action));
            slot.touch.point(key, platform::animations(), Instant::now());
            if slot.touch.moving(Instant::now()) {
                unsafe { SetTimer(self.main, TOUCH, MOTION_MS, None) };
            }
            slot.hover = hover;
            slot.dirty = true;
            self.show(index, self.slots[index].spot);
        }
    }

    /// Mengakhiri klik atau geser.
    fn release(&mut self, x: i32) {
        let Some(drag) = self.drag.take() else { return };
        let _ = unsafe { ReleaseCapture() };
        self.let_go(drag.slot);
        if drag.moved {
            let _ = unsafe { KillTimer(self.main, HOLD) };
            if let Some(target) = drag.target {
                self.light_up(target, None);
                self.cfg.merge(self.modules[drag.slot].id(), self.modules[target].id());
                self.save_config();
                self.refresh();
            } else {
                self.drop_module(drag.slot);
            }
            return;
        }
        let slot = &self.slots[drag.slot];
        let Some(hit) = hit(slot, x) else { return };
        let owner = smart::owner(&self.modules, drag.slot);
        let mut clicked = self.modules[owner].click(hit.action, &self.cfg);
        // Yang tidak punya pop-up cukup dibuka pengaturannya.
        if owner != drag.slot && matches!(clicked, Clicked::OpenPopup) && self.modules[owner].popup(&self.cfg).is_none() {
            clicked = Clicked::OpenSettings;
        }
        self.waiting = None;
        match clicked {
            Clicked::OpenSettings => platform::open_settings(self.modules[owner].id()),
            Clicked::OpenPopup => {
                let shown = self.popup.as_ref().filter(|p| p.slot == drag.slot).map(|p| p.pinned);
                let just_closed =
                    self.closed.is_some_and(|(slot, at)| slot == drag.slot && at.elapsed().as_millis() < 400);
                match shown {
                    Some(true) => self.close_popup(),
                    // Sudah terbuka karena ditunjuk mouse, jadi cukup ditahan.
                    Some(false) => self.pin_popup(),
                    None if just_closed => {}
                    None => self.open_popup(drag.slot, owner, true),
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

    /// Gulir biasa diteruskan ke modulnya, misalnya untuk volume.
    fn scroll(&mut self, hwnd: HWND, steps: i32) {
        let Some(index) = self.slot_of(hwnd) else { return };
        if steps != 0 && self.modules[index].scroll(steps, &self.cfg) {
            self.refresh();
        }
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
        self.open_panel(slot, None, Box::new(MenuPanel::new(module)), true);
    }

    fn run(&mut self, command: Command) {
        let before = self.cfg.clone();
        match command {
            Command::Module(index, id) => self.modules[index].menu_click(id, &mut self.cfg),
            Command::Toggle(id) => self.cfg.toggle(id),
            Command::Mode(id, mode) => self.cfg.set_display(id, Display { mode, ..self.cfg.display(id) }),
            Command::Zoom(id, zoom) => self.cfg.set_display(id, Display { zoom, ..self.cfg.display(id) }),
            Command::Style(index, key) => self.modules[index].set_style(key, &mut self.cfg),
            Command::Merge(moved, target) => self.cfg.merge(moved, target),
            Command::Split(id) => self.cfg.put(id, None),
            Command::Dissolve(id) => self.cfg.dissolve(id),
            Command::AutoFit => self.cfg.auto_fit = !self.cfg.auto_fit,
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
    /// Menulis letak semua modul dan bagian pop-up ke `uji.txt`.
    pub const WM_DUMP: u32 = WM_TEST + 1;
    /// Seretan buatan ke jendela di `wparam`, dengan isi dari `uji-seret.txt`.
    pub const WM_LURE: u32 = WM_TEST + 2;
    pub static CURSOR: Mutex<Option<(i32, i32)>> = Mutex::new(None);
}

/// Meminta Windows memberi tahu saat mouse meninggalkan window ini.
fn watch_leave(hwnd: HWND) {
    // Mouse buatan tidak pernah benar-benar ada di atasnya.
    #[cfg(debug_assertions)]
    if test_input::CURSOR.lock().unwrap().is_some() {
        return;
    }
    let size = size_of::<TRACKMOUSEEVENT>() as u32;
    let mut track = TRACKMOUSEEVENT { cbSize: size, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

fn hit(slot: &Slot, x: i32) -> Option<Hit> {
    slot.hits.iter().find(|h| (h.left..h.right).contains(&x)).copied()
}

/// Dipanggil penerima seretan, selalu di thread ini juga.
fn caught(hwnd: HWND, event: Event) {
    with_app(|app| app.catch(hwnd, event));
}

fn config_warning(owner: HWND, error: &str) {
    platform::notify(owner, "config.toml tidak bisa dibaca", error, false);
}

extern "system" fn widget_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let x: i32 = (lparam.0 as i16).into();
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            watch_leave(hwnd);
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
        WM_MOUSEWHEEL => {
            let notches = i32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as i32;
            with_app(|app| app.scroll(hwnd, notches));
        }
        // Dikirim juga oleh `ReleaseCapture` kita sendiri, tapi saat itu `App` sedang dipinjam.
        WM_CAPTURECHANGED => {
            with_app(|app| {
                app.aim(None);
                if let Some(drag) = app.drag.take() {
                    app.let_go(drag.slot);
                }
            });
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
            watch_leave(hwnd);
            // Bit pertama di `wparam` berarti tombol kiri sedang ditekan.
            let pressed = wparam.0 & 1 != 0;
            let lifted = with_app(|app| {
                let distance = app.theme.whole_px(DRAG_START);
                let items = app.popup.as_mut().filter(|_| pressed)?.lift(x, y, distance)?;
                Some((app.main, items))
            });
            // Kalau tombolnya keburu dilepas, Windows akan langsung menjatuhkannya di bawah mouse.
            if let Some((owner, items)) = lifted.flatten().filter(|_| unsafe { GetKeyState(VK_LBUTTON.0.into()) } < 0) {
                // Baru kembali setelah dilepas, dan selama itu tick tetap jalan.
                let accepted = throw::throw(owner, &items);
                with_app(|app| app.thrown(&items, accepted));
                return LRESULT(0);
            }
            with_app(|app| {
                let Some(popup) = &mut app.popup else { return };
                let freed = !pressed && popup.let_go();
                let moved = popup.mouse_move(x, y) || freed;
                match popup.drag(x).filter(|_| moved) {
                    Some(response) => app.respond(response),
                    None if moved => app.show_popup(),
                    None => {}
                }
            });
        }
        WM_LBUTTONUP => {
            with_app(|app| {
                if let Some(response) = app.popup.as_mut().and_then(Popup::drop_lift) {
                    app.respond(response);
                }
                if app.popup.as_mut().is_some_and(Popup::let_go) {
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
                k if k == VK_UP.0 => Key::Up,
                k if k == VK_DOWN.0 => Key::Down,
                k if k == VK_LEFT.0 => Key::Left,
                k if k == VK_RIGHT.0 => Key::Right,
                k if k == VK_HOME.0 => Key::Home,
                k if k == VK_END.0 => Key::End,
                k if k == VK_DELETE.0 => Key::Delete,
                _ => return LRESULT(0),
            };
            with_app(|app| {
                let response = app.popup.as_mut().map_or(Response::Stay, |popup| popup.key(key));
                app.respond(response);
            });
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
                let Some(popup) = app.popup.as_mut().filter(|p| p.hwnd == hwnd) else { return };
                if popup.sticky() || throw::is_throwing() {
                    popup.focused = false;
                } else {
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
                HOLD => app.held(),
                FOLD => app.fold_frame(),
                TOUCH => app.touch_frame(),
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
        WM_CLIPBOARDUPDATE => {
            with_app(|app| app.to_recorder(Job::Changed));
        }
        WM_HOTKEY => {
            with_app(|app| app.shortcut(wparam.0));
        }
        platform::WM_OPENED_AGAIN => {
            platform::notify(hwnd, "Sekilas sudah berjalan", "Klik kanan modul di taskbar untuk mengaturnya.", false);
        }
        #[cfg(debug_assertions)]
        test_input::WM_TEST => *test_input::CURSOR.lock().unwrap() = Some((wparam.0 as i32, lparam.0 as i32)),
        #[cfg(debug_assertions)]
        test_input::WM_DUMP => {
            with_app(|app| app.dump());
        }
        #[cfg(debug_assertions)]
        test_input::WM_LURE => crate::shelf::catch::pretend(HWND(wparam.0 as *mut _), lparam.0),
        WM_CLOSE => unsafe { PostQuitMessage(0) },
        platform::WM_TRAY => {
            let event = lparam.0 as u32;
            if matches!(event, WM_RBUTTONUP | WM_LBUTTONUP | NIN_BALLOONUSERCLICK) {
                with_app(|app| {
                    let at = cursor();
                    app.tray = RECT { left: at.x, right: at.x, top: at.y, bottom: at.y };
                    if event != NIN_BALLOONUSERCLICK {
                        app.open_menu(TRAY, None);
                    } else {
                        app.show_topic();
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
        // Syarat untuk menerima dan melempar seretan. Thread ini tidak boleh memakai COM dengan cara lain.
        let _ = OleInitialize(None);
        let _mutex = CreateMutexW(None, true, INSTANCE)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_icon_equals_a_full_repaint() {
        let weather = |top: &str| Element::Weather {
            sky: modules::Sky::Rain, night: false, moves: true, top: top.into(), bottom: "Hujan".into(), action: 0,
        };
        let fan = |value: &str| Element::Fan {
            label: "RPM".into(), value: value.into(), widest: "0.000", speed: 1.0, look: Default::default(), action: 0,
        };
        for element in [weather("27°"), weather(""), fan("3.600"), fan("")] {
            let (elements, coat) = ([element], Coat::default());
            let mut theme = Theme::new(144, false);
            let full = |theme: &Theme| {
                let mut canvas = Canvas::new(8, 8).unwrap();
                theme.paint(&mut canvas, &elements, (160, 48), 1.0, None).unwrap();
                canvas
            };
            theme.held.set(Some(Icon::default()));
            let mut canvas = full(&theme);
            let icon = theme.held.take().unwrap();
            let below = canvas.copy(icon.a);
            let mut live = Live { canvas, icon, below };
            for step in 1..4 {
                (theme.clock, theme.turn) = (step as f32 * 0.7, step as f32 * 0.13);
                live.step(&theme, &coat);
                // Latar yang sudah bisa diklik membulatkan campurannya paling banyak satu tingkat.
                let (mut ours, mut wanted) = (live.canvas, full(&theme));
                let apart = |(a, b): (&u32, &u32)| a.to_le_bytes().iter().zip(b.to_le_bytes()).map(|(a, b)| a.abs_diff(b)).max().unwrap();
                let worst = ours.pixels().iter().zip(wanted.pixels().iter()).map(apart).max().unwrap();
                assert!(worst <= 1, "{elements:?} {step}: {worst}");
                live.canvas = ours;
            }
        }
    }

    /// Lama tiap langkah di thread utama: `cargo test --release tick_costs -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn tick_costs() {
        fn time<T>(name: &str, mut work: impl FnMut() -> T) {
            const ROUNDS: u32 = 200;
            let start = Instant::now();
            for _ in 0..ROUNDS {
                std::hint::black_box(work());
            }
            println!("{name}: {:.1} us", start.elapsed().as_secs_f64() * 1e6 / f64::from(ROUNDS));
        }
        let mut cfg = Config::default();
        cfg.modules = modules::IDS.map(String::from).to_vec();
        cfg.weather.city = "Jakarta".into();
        let mut all = modules::all(&cfg);
        for _ in 0..8 {
            for module in &mut all {
                module.tick(&cfg);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        time("mencari taskbar", Taskbar::find);
        time("layar penuh", platform::look_for_cover);
        time("tema", platform::taskbar_is_light);
        time("waktu config", Config::modified);
        time("animasi", platform::animations);
        let theme = Theme::new(120, false);
        let mut canvas = Canvas::new(8, 8).unwrap();
        for index in 0..all.len() {
            let id = all[index].id();
            time(&format!("{id} tick"), || all[index].tick(&cfg).is_some());
            time(&format!("{id} isi"), || modules::levels(&all, index, &cfg));
            let levels = modules::levels(&all, index, &cfg);
            let Some(full) = levels.first() else { continue };
            let width = theme.widths(full, 1.0).ideal;
            time(&format!("{id} ukur"), || theme.widths(full, 1.0));
            time(&format!("{id} gambar"), || theme.paint(&mut canvas, full, (width, 60), 1.0, None));
        }
        let weather = all.iter().find(|m| m.id() == "weather").unwrap();
        let mut popup = Popup::new(HWND::default(), 0, true, weather.popup(&cfg).unwrap()).unwrap();
        time("pop-up cuaca", || popup.show(&theme, RECT::default(), RECT::default()));
        for sky in [modules::Sky::Clear, modules::Sky::Rain, modules::Sky::Storm] {
            time(&format!("ikon {sky:?}"), || crate::sky::draw(&mut canvas, crate::canvas::Area::new(2.0, 2.0, 35.0, 35.0), sky, false, Some(1.0)));
        }
        time("langit pop-up", || popup.step(&theme));
    }
}
