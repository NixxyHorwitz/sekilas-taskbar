//! Jendela pengaturan. Berjalan sebagai proses sendiri dan hanya selama dibuka.
//!
//! Hubungannya dengan widget hanya lewat `config.toml` dan `todo.json`: jendela ini menulis
//! lalu memberi tahu widget, dan membaca ulang saat widget yang mengubahnya.

mod map;
mod pages;
mod preview;
mod style;

use crate::config::{Config, DRAWERS, SYSTEM, modified};
use crate::modules::{self, Detail, Element, Module, glyph};
use crate::news::{self, News};
use crate::platform;
use crate::store::{History, Notebook};
use crate::taskbar::{self, Taskbar};
use crate::widget::MAIN_CLASS;
use eframe::egui::{self, Align2, Rect, Sense, Stroke, TextureHandle, vec2};
use pages::Search;
use preview::Previews;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime};
use style::{Palette, icon, strong, switch, text};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, PCWSTR, Result, w};

const TEST: bool = cfg!(debug_assertions);
const TITLE: PCWSTR = if TEST { w!("Pengaturan Sekilas Uji") } else { w!("Pengaturan Sekilas") };
const HOOK_CLASS: PCWSTR = if TEST { w!("SekilasSettingsUji") } else { w!("SekilasSettings") };
const INSTANCE: PCWSTR = if TEST { w!("Local\\SekilasSettingsUji") } else { w!("Local\\SekilasSettingsInstance") };
/// Dikirim instance kedua: tampilkan jendela, di halaman modul `wparam - 1` kalau bukan nol.
const WM_SHOW: u32 = WM_APP + 10;
const POLL: Duration = Duration::from_millis(500);

/// Halaman yang diminta dari luar, ditambah satu. Nol berarti tidak ada.
static REQUESTED: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Look,
    General,
    Module(usize),
}

struct App {
    cfg: Config,
    /// Isi file yang terakhir ditulis atau dibaca.
    saved: Config,
    stamp: Option<SystemTime>,
    broken: Option<String>,
    modules: Vec<Box<dyn Module>>,
    page: Page,
    previews: Previews,
    book: Notebook,
    book_stamp: Option<SystemTime>,
    notes_tab: bool,
    draft: String,
    history: History,
    search: Search,
    bar: Option<Taskbar>,
    /// Modul yang sedang digeser di peta, dan titik yang dipegang mouse.
    drag: Option<(usize, f32)>,
    /// Modul yang sedang ditindih saat menggeser di peta, dan sejak kapan.
    over: Option<(usize, Instant)>,
    running: bool,
    autostart: bool,
    starting: Option<Instant>,
    polled: Option<Instant>,
    frame: Instant,
    logo: Option<TextureHandle>,
    confirm_reset: bool,
    /// Folder proyek yang sedang dipilih di jendela Windows.
    picked: Option<std::sync::mpsc::Receiver<String>>,
    /// Yang baru di halaman yang sedang dibuka, dan halaman mana itu.
    fresh: Vec<&'static News>,
    read: Option<Page>,
    /// Halaman baru saja diganti, jadi mulai lagi dari atas.
    to_top: bool,
}

/// Penjelasan singkat tiap modul.
fn about(id: &str) -> &'static str {
    match id {
        id if DRAWERS.contains(&id) => "Menyimpan modul lain di balik satu tombol",
        SYSTEM => "Beberapa statistik jadi satu, dengan rincian lengkap saat diklik",
        "volume" => "Volume laptop dan tiap aplikasi, bisa digulir langsung di taskbar",
        "mic" => "Menyalakan dan mematikan mikrofon dengan sekali klik",
        "calendar" => "Tanggal hari ini dan kalender sebulan",
        "stopwatch" => "Penghitung waktu dengan jeda dan ulang",
        "prayer" => "Waktu salat berikutnya, dihitung di komputer ini",
        "actions" => "Tangkap layar, kunci laptop, dan pintasan milikmu",
        "weather" => "Suhu, prakiraan enam hari, dan kapan hujan turun",
        "media" => "Lagu yang sedang diputar, lirik berjalan, dan kontrolnya",
        "todo" => "Daftar tugas dengan pengingat, dan catatan",
        "pomodoro" => "Timer fokus dan istirahat",
        "cpu" => "Pemakaian prosesor",
        "ram" => "Pemakaian memori",
        "gpu" => "Pemakaian kartu grafis",
        "gpu_temp" => "Suhu kartu grafis",
        "fan" => "Putaran kipas laptop, dengan kipas yang ikut berputar",
        "net" => "Kecepatan unduh dan unggah",
        "disk" => "Ruang penyimpanan yang terpakai",
        "battery" => "Sisa baterai dan status pengisian",
        "clock" => "Jam di kota lain",
        "countdown" => "Sisa hari menuju tanggal penting",
        "guard" => "Memberi tahu kenapa laptop berat, dan membantu membereskannya",
        "privacy" => "Tanda saat mikrofon atau kamera dipakai, dan oleh siapa",
        "clipboard" => "Semua yang disalin, termasuk gambar, tersimpan dan bisa ditempel lagi",
        "work" => "Merekam sesi kerjamu dan merangkumnya, harian maupun mingguan",
        "shelf" => "Tempat singgah untuk file, foto, tautan, dan teks yang diseret",
        "smart" => "Satu tempat yang isinya berganti ke yang sedang penting",
        "quake" => "Gempa terbaru dari BMKG dan jaraknya dari kotamu",
        _ => "",
    }
}

fn widget_window() -> Option<HWND> {
    unsafe { FindWindowW(MAIN_CLASS, None) }.ok()
}

impl App {
    fn new(cc: &eframe::CreationContext, page: Page) -> Option<Self> {
        style::install(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        platform::set_wake_hook(move || ctx.request_repaint());
        let (cfg, broken) = match Config::load() {
            Ok(cfg) => (cfg, None),
            Err(error) => (Config::default(), Some(error)),
        };
        let logo = logo().map(|image| cc.egui_ctx.load_texture("logo", image, egui::TextureOptions::LINEAR));
        let mut app = Self {
            modules: modules::all(&cfg),
            saved: cfg.clone(),
            cfg,
            stamp: Config::modified(),
            broken,
            page,
            previews: Previews::new(platform::taskbar_is_light())?,
            book: Notebook::default(),
            book_stamp: None,
            notes_tab: false,
            draft: String::new(),
            history: History::load(),
            search: Search::default(),
            bar: None,
            drag: None,
            over: None,
            running: widget_window().is_some(),
            autostart: platform::autostart_enabled(),
            starting: None,
            polled: None,
            frame: Instant::now(),
            logo,
            confirm_reset: false,
            picked: None,
            fresh: Vec::new(),
            read: None,
            to_top: true,
        };
        // Membuka Sekilas dari Start berarti pengguna ingin widgetnya tampil juga.
        if app.cfg.enabled && !app.running {
            app.start_widget();
        }
        Some(app)
    }

    fn start_widget(&mut self) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--widget").spawn();
            self.starting = Some(Instant::now());
        }
    }

    fn active(&self) -> bool {
        self.cfg.enabled && (self.running || self.starting.is_some())
    }

    fn set_active(&mut self, on: bool) {
        self.cfg.enabled = on;
        self.save();
        if on && !self.running {
            self.start_widget();
        } else if !on {
            self.starting = None;
        }
    }

    fn save(&mut self) {
        self.cfg.save();
        self.broken = None;
        self.stamp = Config::modified();
        self.saved = self.cfg.clone();
        if let Some(widget) = widget_window() {
            let _ = unsafe { PostMessageW(widget, platform::WM_RELOAD, WPARAM(0), LPARAM(0)) };
        }
    }

    /// Pekerjaan berkala: status widget, perubahan file dari luar, dan data pratinjau.
    fn poll(&mut self) {
        self.running = widget_window().is_some();
        if self.running || self.starting.is_some_and(|at| at.elapsed() > Duration::from_secs(5)) {
            self.starting = None;
        }
        self.previews.light = platform::taskbar_is_light();
        self.autostart = platform::autostart_enabled();
        self.bar = Taskbar::find();
        let stamp = Config::modified();
        if stamp != self.stamp && self.cfg == self.saved {
            self.stamp = stamp;
            match Config::load() {
                Ok(cfg) => {
                    self.saved = cfg.clone();
                    self.cfg = cfg;
                    self.broken = None;
                }
                Err(error) => self.broken = Some(error),
            }
        }
        let stamp = Notebook::modified();
        if stamp != self.book_stamp {
            self.book_stamp = stamp;
            if let Ok(book) = Notebook::load() {
                self.book = book;
            }
        }
        if let Page::Module(index) = self.page {
            if self.modules[index].id() == "pomodoro" && modified(&History::path()).is_some() {
                self.history = History::load();
            }
        }
        // Pratinjau butuh data semua modul, termasuk yang tidak ditampilkan di taskbar.
        let mut all = self.cfg.clone();
        all.modules = self.modules.iter().map(|m| m.id().to_string()).collect();
        all.alerts.clear();
        for module in &mut self.modules {
            module.tick(&all);
        }
        // Pratinjau Modul Pintar tidak peduli apa saja yang sudah tampil.
        all.smart = crate::config::SmartConfig { skip_visible: false, watch: Vec::new(), ..self.cfg.smart.clone() };
        all.modules = self.cfg.smart.watch.clone();
        all.modules.push(modules::smart::ID.into());
        modules::smart::weigh(&mut self.modules, &all);
    }

    fn save_book(&mut self) {
        self.book.save();
        self.book_stamp = Notebook::modified();
    }

    /// Tampilan modul saat ini, atau contoh kalau sedang tidak ada isinya.
    fn sample(&self, index: usize, detail: Detail) -> Vec<Element> {
        self.sample_with(&self.cfg, index, detail)
    }

    fn sample_with(&self, cfg: &Config, index: usize, detail: Detail) -> Vec<Element> {
        modules::sample(&self.modules, index, cfg, detail)
    }

    /// Laci tambahan baru ditampilkan setelah dipakai.
    fn listed(&self) -> Vec<usize> {
        let used = |id: &str| !DRAWERS[1..].contains(&id) || self.cfg.shows(id);
        (0..self.modules.len()).filter(|&i| used(self.modules[i].id())).collect()
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = Palette::of(ui);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if let Some(logo) = &self.logo {
                ui.add(egui::Image::new(logo).fit_to_exact_size(vec2(30.0, 30.0)));
            }
            ui.add_space(2.0);
            ui.label(egui::RichText::new("Sekilas").font(strong(18.0)));
        });
        ui.add_space(10.0);

        // Sakelar utama selalu terlihat dari halaman mana pun.
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
        ui.painter().rect_filled(rect, 10.0, p.card);
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0_f32, p.line), egui::StrokeKind::Inside);
        let mut active = self.active();
        let (state, ink) = if active { ("Aktif", p.good) } else { ("Nonaktif", p.dim) };
        ui.painter().circle_filled(rect.left_center() + vec2(16.0, 0.0), 4.0, ink);
        ui.painter().text(rect.left_center() + vec2(28.0, -8.0), Align2::LEFT_CENTER, state, strong(13.5), p.text);
        ui.painter().text(rect.left_center() + vec2(28.0, 9.0), Align2::LEFT_CENTER, "di taskbar", text(11.5), p.dim);
        let place = Rect::from_center_size(rect.right_center() - vec2(32.0, 0.0), vec2(40.0, 22.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place));
        if switch(&mut child, &mut active).changed() {
            self.set_active(active);
        }
        ui.add_space(8.0);

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            self.link(ui, Page::Home, '\u{E80F}', "Beranda", None);
            self.link(ui, Page::Look, '\u{E790}', "Tampilan", None);
            self.link(ui, Page::General, '\u{E713}', "Umum", None);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(egui::RichText::new("Modul").font(text(12.0)).color(p.dim));
            });
            for index in self.listed() {
                let (id, name) = (self.modules[index].id(), self.modules[index].name());
                self.link(ui, Page::Module(index), glyph(id), name, Some(self.cfg.shows(id)));
            }
            ui.add_space(12.0);
        });
    }

    fn link(&mut self, ui: &mut egui::Ui, page: Page, glyph: char, label: &str, shown: Option<bool>) {
        let p = Palette::of(ui);
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
        let here = self.page == page;
        if here || response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, 7.0, if here { p.card } else { p.card.gamma_multiply(0.6) });
        }
        if here {
            let mark = Rect::from_center_size(rect.left_center() + vec2(2.0, 0.0), vec2(3.0, 16.0));
            ui.painter().rect_filled(mark, 1.5, p.accent);
        }
        let ink = if here { p.text } else { p.text.gamma_multiply(0.85) };
        let glyph_ink = if here { p.accent } else { p.dim };
        ui.painter().text(rect.left_center() + vec2(21.0, 0.0), Align2::CENTER_CENTER, glyph, icon(15.0), glyph_ink);
        ui.painter().text(rect.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, label, text(13.5), ink);
        let key = self.key(page);
        if news::unseen(&self.cfg.news).iter().any(|n| Some(n.page) == key) {
            let dot = rect.left_center() + vec2(29.0, -7.0);
            ui.painter().circle_filled(dot, 5.0, if here { p.card } else { p.side });
            ui.painter().circle_filled(dot, 3.5, style::FRESH);
            response.clone().on_hover_text("Ada yang baru di sini");
        }
        if shown == Some(true) {
            ui.painter().circle_filled(rect.right_center() - vec2(13.0, 0.0), 3.0, p.good);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.go(page);
        }
    }

    /// Nama halaman di daftar fitur baru.
    fn key(&self, page: Page) -> Option<&'static str> {
        match page {
            Page::Home => None,
            Page::Look => Some(news::LOOK),
            Page::General => Some(news::GENERAL),
            Page::Module(index) => Some(self.modules[index].id()),
        }
    }

    fn page_of(&self, key: &str) -> Option<Page> {
        match key {
            news::LOOK => Some(Page::Look),
            news::GENERAL => Some(Page::General),
            id => self.modules.iter().position(|m| m.id() == id).map(Page::Module),
        }
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        self.confirm_reset = false;
        self.to_top = true;
        self.polled = None;
    }

    fn banner(&mut self, ui: &mut egui::Ui) {
        let p = Palette::of(ui);
        if let Some(error) = &self.broken {
            let message = format!("config.toml tidak bisa dibaca: {error}. Perubahan berikutnya akan memakai setelan bawaan; file lama disalin ke config.toml.bak.");
            egui::Frame::new().fill(p.bad.gamma_multiply(0.18)).corner_radius(8).inner_margin(12).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(egui::RichText::new(message).font(text(13.0)));
            });
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.polled.is_none_or(|at| at.elapsed() >= POLL) {
            self.poll();
            self.polled = Some(Instant::now());
        }
        let requested = REQUESTED.swap(0, Relaxed);
        if requested > 0 && requested <= self.modules.len() {
            self.go(Page::Module(requested - 1));
        }
        let now = Instant::now();
        let elapsed = now.duration_since(std::mem::replace(&mut self.frame, now)).as_secs_f32().min(0.1);
        let spin = self.modules.iter().flat_map(|m| m.view(&self.cfg, Detail::Full)).find_map(|e| e.spin());
        self.previews.turn = (self.previews.turn + spin.unwrap_or(0.0) * elapsed).fract();

        if self.read != Some(self.page) {
            self.read = Some(self.page);
            self.fresh = self.key(self.page).map_or(Vec::new(), |key| news::read(&mut self.cfg.news, key));
            style::mark_fresh(ctx, self.fresh.iter().map(|n| n.section).collect());
        }

        let p = Palette::new(ctx.style().visuals.dark_mode);
        egui::SidePanel::left("menu")
            .exact_width(212.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(p.side).inner_margin(egui::Margin::symmetric(10, 0)))
            .show(ctx, |ui| self.sidebar(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.page)).show(ctx, |ui| {
            let id = match self.page {
                Page::Module(index) => index + 10,
                Page::Home => 0,
                Page::Look => 1,
                Page::General => 2,
            };
            let mut area = egui::ScrollArea::vertical().id_salt(id).auto_shrink(false);
            if std::mem::take(&mut self.to_top) {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show(ui, |ui| {
                let side = ((ui.available_width() - 760.0) / 2.0).max(26.0);
                let mut area = ui.available_rect_before_wrap().shrink2(vec2(side, 0.0));
                area.min.y += 22.0;
                ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                    self.banner(ui);
                    self.news_note(ui);
                    match self.page {
                        Page::Home => self.home_page(ui),
                        Page::Look => self.look_page(ui),
                        Page::General => self.general_page(ui),
                        Page::Module(index) => self.module_page(ui, index),
                    }
                    ui.add_space(28.0);
                });
            });
        });

        // Ditulis setelah mouse dilepas, supaya menggeser slider tidak menulis file terus-menerus.
        if self.cfg != self.saved && !ctx.input(|i| i.pointer.any_down()) {
            self.save();
        }
        let fan_visible = spin.is_some() && self.fan_visible() && ctx.input(|i| i.focused);
        ctx.request_repaint_after(if fan_visible { Duration::from_millis(33) } else { POLL });
    }

    #[cfg(debug_assertions)]
    fn raw_input_hook(&mut self, _ctx: &egui::Context, input: &mut egui::RawInput) {
        test_input::feed(input);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.cfg != self.saved {
            self.save();
        }
    }
}

impl App {
    fn fan_visible(&self) -> bool {
        match self.page {
            Page::Home => true,
            Page::Module(index) => self.modules[index].id() == "fan",
            _ => false,
        }
    }
}

/// Mengambil gambar 64 piksel dari ikon yang sama dengan ikon exe.
fn logo() -> Option<egui::ColorImage> {
    let data = icon_data()?;
    Some(egui::ColorImage::from_rgba_unmultiplied([data.width as usize, data.height as usize], &data.rgba))
}

fn icon_data() -> Option<egui::IconData> {
    const ICO: &[u8] = include_bytes!("../../assets/sekilas.ico");
    let count = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    let entry = (0..count).map(|i| &ICO[6 + 16 * i..][..16]).find(|entry| entry[0] == 64)?;
    let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
    eframe::icon_data::from_png_bytes(&ICO[field(12)..][..field(8)]).ok()
}

/// Jendela tersembunyi milik jendela pengaturan yang sedang terbuka.
fn hook_window() -> Option<HWND> {
    unsafe { FindWindowExW(HWND_MESSAGE, None, HOOK_CLASS, None) }.ok()
}

/// Menutup jendela pengaturan yang terbuka, dan mengembalikan id prosesnya.
pub fn close_running() -> Option<u32> {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hook_window()?, Some(&mut pid));
        PostMessageW(FindWindowW(None, TITLE).ok()?, WM_CLOSE, WPARAM(0), LPARAM(0)).ok()?;
    }
    Some(pid)
}

/// Input buatan untuk uji otomatis, supaya mouse pengguna tidak perlu digerakkan.
#[cfg(debug_assertions)]
mod test_input {
    use eframe::egui::{Event, Modifiers, PointerButton, RawInput, Theme, pos2};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

    pub const WM_TEST: u32 = super::WM_SHOW + 1;
    static QUEUE: Mutex<Vec<(usize, isize)>> = Mutex::new(Vec::new());

    static LIGHT: AtomicBool = AtomicBool::new(false);

    /// `kind`: 0 gerak, 1 tekan, 2 lepas (posisi di `value`), 3 mengetik satu huruf, 4 tema terang.
    pub fn push(kind: usize, value: isize) {
        if kind == 4 {
            LIGHT.store(value != 0, Relaxed);
            return;
        }
        QUEUE.lock().unwrap().push((kind, value));
        crate::platform::wake();
    }

    /// Satu kejadian per gambar, seperti input sungguhan yang datang berurutan.
    pub fn feed(input: &mut RawInput) {
        if LIGHT.load(Relaxed) {
            input.system_theme = Some(Theme::Light);
        }
        let mut queue = QUEUE.lock().unwrap();
        if queue.is_empty() {
            return;
        }
        let (kind, value) = queue.remove(0);
        if kind == 3 {
            input.events.extend(char::from_u32(value as u32).map(|c| Event::Text(c.into())));
        } else {
            let pos = pos2((value & 0xFFFF) as f32, (value >> 16) as f32);
            input.events.retain(|e| !matches!(e, Event::PointerGone));
            input.events.push(Event::PointerMoved(pos));
            if kind > 0 {
                let (button, pressed, modifiers) = (PointerButton::Primary, kind == 1, Modifiers::NONE);
                input.events.push(Event::PointerButton { pos, button, pressed, modifiers });
            }
        }
        if !queue.is_empty() {
            crate::platform::wake();
        }
    }
}

extern "system" fn hook_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    #[cfg(debug_assertions)]
    if msg == test_input::WM_TEST {
        test_input::push(wparam.0, lparam.0);
        return LRESULT(0);
    }
    if msg != WM_SHOW {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    REQUESTED.store(wparam.0, Relaxed);
    unsafe {
        if let Ok(window) = FindWindowW(None, TITLE) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
    platform::wake();
    LRESULT(0)
}

/// Membuka jendela, atau memunculkan yang sudah terbuka. `page` adalah id modul.
pub fn run(page: &str) -> Result<()> {
    let index = modules::IDS.iter().position(|id| *id == page);
    unsafe {
        let _mutex = CreateMutexW(None, true, INSTANCE)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(running) = hook_window() {
                let mut pid = 0;
                GetWindowThreadProcessId(running, Some(&mut pid));
                let _ = AllowSetForegroundWindow(pid);
                let _ = PostMessageW(running, WM_SHOW, WPARAM(index.map_or(0, |i| i + 1)), LPARAM(0));
            }
            return Ok(());
        }
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(hook_proc),
            hInstance: module.into(),
            lpszClassName: HOOK_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        let style = WINDOW_STYLE::default();
        CreateWindowExW(WINDOW_EX_STYLE::default(), HOOK_CLASS, None, style, 0, 0, 0, 0, HWND_MESSAGE, None, module, None)?;
    }
    taskbar::watch_buttons();

    let mut viewport =
        egui::ViewportBuilder::default().with_inner_size([1000.0, 750.0]).with_min_inner_size([760.0, 520.0]);
    if let Some(icon) = icon_data() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let title = unsafe { TITLE.to_string() }.unwrap_or_default();
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            let page = index.map_or(Page::Home, Page::Module);
            App::new(cc, page).map(|app| Box::new(app) as Box<dyn eframe::App>).ok_or("GDI tidak tersedia".into())
        }),
    )
    .map_err(|error| Error::new(E_FAIL, format!("Jendela tidak bisa dibuka: {error}")))
}
