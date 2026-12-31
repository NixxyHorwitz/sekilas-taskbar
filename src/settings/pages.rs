//! Isi tiap halaman.

use super::map::taskbar_color;
use super::style::{
    self, Palette, bars, button, card, color_row, field, icon, icon_button, note, primary, row, section, segmented,
    slider, strong, switch, text,
};
use super::{App, Page, about};
use crate::config::{
    Chime, Config, DRAWER, Display, FanSource, Link, Look, Mode, STATS, SYSTEM, Shape, Side, WeatherConfig, ZOOM, accepts, is_drawer, is_stat,
};
use crate::modules::weather::{Place, search};
use crate::modules::{Detail, Element, actions, clock, countdown, glyph, prayer, stats};
use crate::modules;
use crate::sound::{self, Event};
use crate::store::{Task, date_text, long_date, parse_date, today, weekday};
use crate::popup::menu::MODES;
use crate::{install, platform, update};
use eframe::egui::{self, Align, Align2, Color32, ComboBox, Layout, Rect, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2, pos2, vec2};
use std::sync::mpsc::{Receiver, channel};

const QUICK_CITIES: [&str; 8] =
    ["Jakarta", "Bandung", "Surabaya", "Yogyakarta", "Semarang", "Medan", "Makassar", "Denpasar"];

/// Pencarian kota yang berjalan di thread lain.
#[derive(Default)]
pub struct Search {
    query: String,
    waiting: Option<Receiver<Result<Vec<Place>, ()>>>,
    /// Langsung memakai hasil pertama, untuk tombol kota cepat.
    first: bool,
    results: Vec<Place>,
    message: &'static str,
}

impl Search {
    fn start(&mut self, name: &str, first: bool) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let _ = sender.send(search(&name, 6));
            platform::wake();
        });
        (self.waiting, self.first, self.message) = (Some(receiver), first, "Mencari…");
        self.results.clear();
    }

    /// Mengembalikan kota kalau sudah bisa langsung dipakai.
    fn finish(&mut self) -> Option<Place> {
        let answer = self.waiting.as_ref()?.try_recv().ok()?;
        self.waiting = None;
        match answer {
            Err(()) => self.message = "Tidak bisa terhubung ke internet.",
            Ok(places) if places.is_empty() => self.message = "Kota tidak ditemukan. Coba ejaan lain.",
            Ok(mut places) => {
                self.message = "";
                if self.first {
                    return Some(places.swap_remove(0));
                }
                self.results = places;
            }
        }
        None
    }
}

/// Gaya siap pakai untuk semua indikator.
fn presets() -> [(&'static str, Look); 9] {
    [
        ("Bawaan", Look::default()),
        ("Minimalis", Look::new(Shape::Text, "auto", true, false)),
        ("Cincin", Look::new(Shape::Ring, "auto", true, false)),
        ("Grafik", Look::new(Shape::Graph, "#4CC2FF", true, false)),
        ("Neon", Look::new(Shape::Line, "#B388FF", true, true)),
        ("Gelombang", Look::new(Shape::Area, "#2ED3B7", true, false)),
        ("Speedometer", Look::new(Shape::Arc, "auto", true, false)),
        ("Lampu", Look::new(Shape::Segments, "auto", true, false)),
        ("Monokrom", Look::new(Shape::Bar, "#E6E6E6", true, false)),
    ]
}

/// Batas awal peringatan, rentangnya, dan satuannya.
fn alert_range(id: &str) -> Option<(u32, std::ops::RangeInclusive<u32>, &'static str)> {
    Some(match id {
        "cpu" | "ram" | "disk" => (90, 50..=99, "%"),
        "gpu" => (95, 50..=99, "%"),
        "gpu_temp" => (85, 50..=100, "°C"),
        "battery" => (20, 5..=60, "%"),
        _ => return None,
    })
}

fn heading(ui: &mut Ui, title: &str, detail: &str) {
    ui.label(egui::RichText::new(title).font(strong(23.0)));
    let p = Palette::of(ui);
    ui.add_space(-4.0);
    ui.label(egui::RichText::new(detail).font(text(13.0)).color(p.dim));
    ui.add_space(6.0);
}

fn choose(ui: &mut Ui, id: &str, current: &str, options: &[String]) -> Option<usize> {
    let mut picked = None;
    ComboBox::from_id_salt(id).selected_text(current).height(260.0).show_ui(ui, |ui| {
        for (option, i) in options.iter().zip(0..) {
            if ui.selectable_label(option == current, option).clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}

impl App {
    /// Menggambar elemen di tengah `rect`. `zoom` adalah ukuran modul pilihan pengguna.
    fn draw_preview(&mut self, ui: &Ui, key: &str, elements: &[Element], rect: Rect, zoom: f32) {
        let points = ui.ctx().pixels_per_point();
        let dpi = (96.0 * points).round() as u32;
        let Some((texture, pixels)) = self.previews.widget(ui.ctx(), key, elements, (dpi, zoom), None) else { return };
        let mut size = pixels / points;
        // Dikecilkan kalau tidak muat, tidak pernah dibesarkan.
        size *= (rect.width() / size.x).min(rect.height() / size.y).min(1.0);
        let place = Rect::from_center_size(rect.center(), size);
        let snapped = Rect::from_min_size((place.min.to_vec2() * points).round().to_pos2() / points, size);
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        ui.painter().image(texture.id(), snapped, whole, Color32::WHITE);
    }

    pub fn home_page(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        heading(ui, "Beranda", "Atur apa saja yang tampil di taskbar.");

        let mut active = self.active();
        let (title, detail) = match (active, self.running) {
            (true, true) => ("Sekilas aktif", "Widget sedang tampil di taskbar."),
            (true, false) => ("Menyalakan Sekilas…", "Widget akan muncul sebentar lagi."),
            _ => ("Sekilas nonaktif", "Taskbar kembali polos. Setelan, tugas, dan catatan tetap tersimpan."),
        };
        card(ui, |ui| {
            row(ui, title, detail, |ui| {
                if switch(ui, &mut active).changed() {
                    self.set_active(active);
                }
                let (word, ink) = if active { ("Aktif", p.good) } else { ("Nonaktif", p.dim) };
                ui.label(egui::RichText::new(word).font(strong(13.5)).color(ink));
            });
        });

        section(ui, "Peta taskbar");
        note(ui, "Seret modul untuk memindahkannya. Tahan di atas modul lain untuk menggabungkan keduanya: statistik jadi satu modul Sistem, yang lain jadi laci.");
        self.taskbar_map(ui);
        ui.horizontal(|ui| {
            if button(ui, "Kembalikan posisi bawaan") {
                self.cfg.positions = Config::default_positions();
            }
            let mut fit = self.cfg.auto_fit;
            if switch(ui, &mut fit).changed() {
                self.cfg.auto_fit = fit;
            }
            ui.label(egui::RichText::new("Rapikan otomatis").font(text(13.0)));
        });

        section(ui, "Modul");
        let gap = 10.0;
        let columns = if ui.available_width() > 560.0 { 3 } else { 2 };
        let width = (ui.available_width() - gap * (columns - 1) as f32) / columns as f32;
        for line in self.listed().chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &index in line {
                    self.module_card(ui, index, vec2(width, 122.0));
                }
            });
        }
    }

    fn module_card(&mut self, ui: &mut Ui, index: usize, size: Vec2) {
        let p = Palette::of(ui);
        let (id, name) = (self.modules[index].id(), self.modules[index].name());
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let line = if response.hovered() { p.accent } else { p.line };
        ui.painter().rect_filled(rect, 10.0, p.card);
        ui.painter().rect_stroke(rect, 10.0, Stroke::new(1.0_f32, line), StrokeKind::Inside);
        let top = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(size.x - 16.0, 62.0));
        ui.painter().rect_filled(top, 7.0, taskbar_color(self.previews.light));
        let elements = self.sample(index, Detail::Full);
        self.draw_preview(ui, &format!("card-{id}"), &elements, top.shrink2(vec2(6.0, 4.0)), 1.0);
        let mut on = self.cfg.shows(id);
        if !on {
            ui.painter().rect_filled(top, 7.0, p.card.gamma_multiply(0.55));
        }
        let middle = rect.bottom() - 26.0;
        ui.painter().text(pos2(rect.left() + 22.0, middle), Align2::CENTER_CENTER, glyph(id), icon(14.0), p.dim);
        let name = match self.cfg.container(id) {
            Some(SYSTEM) => &format!("{name} · di Sistem"),
            Some(_) => &format!("{name} · di laci"),
            None => name,
        };
        let label = Rect::from_min_max(pos2(rect.left() + 36.0, middle - 14.0), pos2(rect.right() - 58.0, middle + 14.0));
        ui.painter().with_clip_rect(label).text(label.left_center(), Align2::LEFT_CENTER, name, text(13.5), p.text);
        let place = Rect::from_center_size(pos2(rect.right() - 32.0, middle), vec2(40.0, 22.0));
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("card", index)).max_rect(place));
        if switch(&mut child, &mut on).changed() {
            self.cfg.toggle(id);
        }
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.go(Page::Module(index));
        }
    }

    pub fn look_page(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        heading(ui, "Tampilan", "Satu gaya untuk semua indikator, dari CPU sampai baterai.");
        section(ui, "Gaya siap pakai");
        let gap = 10.0;
        let width = (ui.available_width() - 2.0 * gap) / 3.0;
        for (chunk, line) in presets().chunks(3).zip(0..) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for ((name, look), column) in chunk.iter().zip(0..) {
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 108.0), Sense::click());
                    let active = stats::LOOK_IDS.iter().all(|id| self.cfg.look(id) == *look);
                    let ink = if active || response.hovered() { p.accent } else { p.line };
                    ui.painter().rect_filled(rect, 10.0, p.card);
                    ui.painter().rect_stroke(rect, 10.0, Stroke::new(if active { 2.0_f32 } else { 1.0 }, ink), StrokeKind::Inside);
                    let top = Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(width - 16.0, 62.0));
                    ui.painter().rect_filled(top, 7.0, taskbar_color(self.previews.light));
                    let elements = [example("CPU", 0.42, look), example("RAM", 0.78, look)];
                    self.draw_preview(ui, &format!("preset-{line}-{column}"), &elements, top.shrink2(vec2(6.0, 4.0)), 1.0);
                    let at = pos2(rect.center().x, rect.bottom() - 19.0);
                    ui.painter().text(at, Align2::CENTER_CENTER, name, text(13.5), p.text);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        for id in stats::LOOK_IDS {
                            self.cfg.looks.insert(id.into(), look.clone());
                        }
                    }
                }
            });
        }
        note(ui, "Tiap modul masih bisa dibedakan dari halamannya masing-masing.");

        section(ui, "Susunan");
        card(ui, |ui| {
            row(ui, "Ukuran semua modul", "Tiap modul masih bisa diatur sendiri, juga dengan Ctrl+gulir di taskbar", |ui| {
                let ids: Vec<_> = self.modules.iter().map(|m| m.id()).collect();
                let mut zoom = ids.iter().map(|id| self.cfg.display(id).zoom).sum::<u32>() / ids.len() as u32;
                if slider(ui, &mut zoom, ZOOM, "%") {
                    for id in ids {
                        self.cfg.set_display(id, Display { zoom, ..self.cfg.display(id) });
                    }
                }
            });
            row(ui, "Rapikan otomatis", "Tanpa celah, pindah ke sisi yang lega, dan judul melebar kalau masih ada ruang", |ui| {
                switch(ui, &mut self.cfg.auto_fit);
            });
            row(ui, "Jarak antar modul", "Makin kecil, makin banyak yang muat", |ui| {
                slider(ui, &mut self.cfg.gap, 0..=40, " px");
            });
        });
    }

    fn updates(&mut self, ui: &mut Ui) {
        section(ui, "Pembaruan");
        card(ui, |ui| {
            let stage = update::stage();
            let (title, detail) = match &stage {
                update::Stage::Idle => (format!("Sekilas {}", update::VERSION), "Belum diperiksa".into()),
                update::Stage::Checking => (format!("Sekilas {}", update::VERSION), "Memeriksa…".into()),
                update::Stage::Current => (format!("Sekilas {}", update::VERSION), "Sudah versi terbaru".into()),
                update::Stage::Available(r) => (format!("Sekilas {} tersedia", r.version), r.notes.join(" · ")),
                update::Stage::Downloading(r, percent) => (format!("Sekilas {}", r.version), format!("Mengunduh {percent}%")),
                update::Stage::Failed(r, error) => {
                    (format!("Sekilas {}", r.as_ref().map_or(update::VERSION, |r| &r.version)), error.clone())
                }
            };
            row(ui, &title, &detail, |ui| match &stage {
                update::Stage::Checking | update::Stage::Downloading(..) => {
                    ui.spinner();
                }
                _ if stage.release().is_some() => {
                    if primary(ui, "Perbarui sekarang") {
                        update::apply();
                    }
                }
                _ => {
                    if button(ui, "Cek sekarang") {
                        self.cfg.updates.skipped.clear();
                        update::check();
                    }
                }
            });
            row(ui, "Cek otomatis", "Dua kali sehari ke GitHub. Pemasangan selalu menunggu persetujuan", |ui| {
                switch(ui, &mut self.cfg.updates.check);
            });
        });
    }

    pub fn general_page(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        heading(ui, "Umum", "Cara Sekilas berjalan di komputer ini.");
        card(ui, |ui| {
            let mut on = self.autostart;
            row(ui, "Jalankan saat Windows menyala", "Widget langsung muncul begitu masuk", |ui| {
                if switch(ui, &mut on).changed() {
                    let exe = std::env::current_exe().ok().filter(|_| on);
                    platform::set_autostart(exe.as_deref());
                    self.autostart = platform::autostart_enabled();
                }
            });
            row(ui, "Jeda pembaruan data", "Lebih jarang berarti lebih hemat baterai", |ui| {
                let options = [(500, "0,5 dtk"), (1000, "1 dtk"), (2000, "2 dtk"), (5000, "5 dtk")];
                segmented(ui, &mut self.cfg.refresh_ms, &options);
            });
            row(ui, "Cuaca bawaan Windows", "Matikan lewat bagian Widget di setelan taskbar", |ui| {
                if button(ui, "Buka setelan taskbar") {
                    platform::open("ms-settings:taskbar", "");
                }
            });
        });

        section(ui, "Data");
        card(ui, |ui| {
            row(ui, "File setelan", "config.toml, bisa diedit manual", |ui| {
                if button(ui, "Buka folder") {
                    if let Some(folder) = Config::path().parent() {
                        platform::open(&folder.display().to_string(), "");
                    }
                }
                if button(ui, "Buka file") {
                    platform::edit_config();
                }
            });
            let detail = if self.confirm_reset { "Tugas dan catatan tidak ikut dihapus. Yakin?" } else { "Semua modul, gaya, dan posisi" };
            row(ui, "Kembalikan setelan bawaan", detail, |ui| {
                if !self.confirm_reset {
                    self.confirm_reset = button(ui, "Kembalikan…");
                    return;
                }
                if ui.button(egui::RichText::new("Ya, kembalikan").color(p.bad)).clicked() {
                    self.cfg = Config { enabled: self.cfg.enabled, ..Config::default() };
                    self.confirm_reset = false;
                }
                if button(ui, "Batal") {
                    self.confirm_reset = false;
                }
            });
        });

        self.updates(ui);

        section(ui, "Tentang");
        card(ui, |ui| {
            row(ui, concat!("Sekilas ", env!("CARGO_PKG_VERSION")), "Data cuaca dari Open-Meteo", |ui| {
                if install::is_installed_copy() {
                    ui.label(egui::RichText::new("Terpasang di Windows").font(text(13.0)).color(p.dim));
                } else if primary(ui, "Pasang ke Windows") {
                    if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe).arg("--install").spawn();
                    }
                }
            });
        });
    }

    pub fn module_page(&mut self, ui: &mut Ui, index: usize) {
        let p = Palette::of(ui);
        let (id, name) = (self.modules[index].id(), self.modules[index].name());
        ui.horizontal(|ui| {
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            ui.painter().rect_filled(tile, 11.0, style::BRAND);
            ui.painter().text(tile.center(), Align2::CENTER_CENTER, glyph(id), icon(20.0), Color32::WHITE);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(egui::RichText::new(name).font(strong(21.0)));
                ui.label(egui::RichText::new(about(id)).font(text(13.0)).color(p.dim));
            });
        });
        ui.add_space(4.0);

        self.detail_tiles(ui, index);
        self.style_tiles(ui, index);
        ui.add_space(4.0);

        card(ui, |ui| {
            let mut on = self.cfg.shows(id);
            row(ui, "Tampilkan di taskbar", "", |ui| {
                if switch(ui, &mut on).changed() {
                    self.cfg.toggle(id);
                }
            });
            if on {
                let now = self.cfg.container(id);
                let mut place = (now.is_none().then(|| self.side_of(index)), now);
                let mut options = vec![((Some(Side::Left), None), "Kiri"), ((Some(Side::Right), None), "Kanan")];
                // Wadah yang sedang dipakai, ditambah satu laci kalau belum ada.
                let any_drawer = Config::containers().any(|c| is_drawer(c) && self.cfg.shows(c));
                for container in Config::containers().filter(|c| accepts(c, id)) {
                    if self.cfg.shows(container) || now == Some(container) || container == DRAWER && !any_drawer {
                        let label = if container == SYSTEM { "Sistem" } else { modules::drawer::name(container) };
                        options.push(((None, Some(container)), label));
                    }
                }
                row(ui, "Letak", "Posisi tepatnya bisa diseret di peta Beranda, atau langsung di taskbar", |ui| {
                    if segmented(ui, &mut place, &options) {
                        self.cfg.put(id, place.1);
                        if let Some(side) = place.0 {
                            self.move_to(index, side);
                        }
                    }
                });
            }
            let mut display = self.cfg.display(id);
            row(ui, "Tampilan", "Otomatis: lengkap selama ada ruang, lalu meringkas sendiri", |ui| {
                segmented(ui, &mut display.mode, &MODES);
            });
            row(ui, "Ukuran", "Bisa juga dengan Ctrl+gulir di atas modulnya", |ui| {
                slider(ui, &mut display.zoom, ZOOM, "%");
            });
            self.cfg.set_display(id, display);
        });

        match id {
            id if is_drawer(id) => self.drawer_page(ui, id),
            SYSTEM => self.system_page(ui),
            "prayer" => self.prayer_page(ui),
            "actions" => self.actions_page(ui),
            "volume" => note(ui, "Gulir di atas modulnya untuk mengubah volume. Klik untuk melihat volume tiap aplikasi."),
            "mic" => note(ui, "Klik modulnya untuk mematikan mikrofon di semua aplikasi. Gulir untuk mengubah kepekaannya."),
            "weather" => self.weather_page(ui),
            "media" => self.media_page(ui),
            "todo" => self.todo_page(ui),
            "pomodoro" => self.pomodoro_page(ui),
            "calendar" | "stopwatch" => {}
            "net" => {
                section(ui, "Satuan");
                card(ui, |ui| {
                    row(ui, "Kecepatan", "Paket internet biasanya memakai Mbps", |ui| {
                        segmented(ui, &mut self.cfg.net.bits, &[(false, "MB/s"), (true, "Mbps")]);
                    });
                });
            }
            "clock" => {
                section(ui, "Kota");
                card(ui, |ui| {
                    row(ui, "Kota", "", |ui| {
                        let names = clock::CITIES.map(|c| c.0.to_string());
                        if let Some(i) = choose(ui, "clock", &self.cfg.clock.city.clone(), &names) {
                            self.cfg.clock.city = names[i].clone();
                        }
                    });
                    row(ui, "Format jam", "", |ui| {
                        segmented(ui, &mut self.cfg.clock.hour12, &[(false, "24 jam"), (true, "12 jam")]);
                    });
                });
            }
            "countdown" => self.countdown_page(ui),
            id if is_stat(id) => self.gauge_page(ui, index, id),
            _ => {}
        }
    }

    /// Tiga tingkat tampilan berdampingan. Mengklik salah satunya mengunci modul di tingkat itu.
    fn detail_tiles(&mut self, ui: &mut Ui, index: usize) {
        let p = Palette::of(ui);
        let id = self.modules[index].id();
        let display = self.cfg.display(id);
        let gap = 8.0;
        let room = ui.available_width() - 2.0 * gap;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let tiles = [(Detail::Full, Mode::Full, 0.5), (Detail::Compact, Mode::Compact, 0.29), (Detail::Mini, Mode::Mini, 0.21)];
            for (detail, mode, share) in tiles {
                let (rect, response) = ui.allocate_exact_size(vec2(room * share, 92.0), Sense::click());
                let chosen = display.mode == mode;
                let ink = if chosen || response.hovered() { p.accent } else { p.line };
                ui.painter().rect_filled(rect, 10.0, taskbar_color(self.previews.light));
                ui.painter().rect_stroke(rect, 10.0, Stroke::new(if chosen { 2.0_f32 } else { 1.0 }, ink), StrokeKind::Inside);
                let elements = self.sample(index, detail);
                let place = Rect::from_min_max(rect.min + vec2(6.0, 6.0), rect.max - vec2(6.0, 24.0));
                self.draw_preview(ui, &format!("detail-{share}"), &elements, place, display.scale());
                let name = MODES.iter().find(|m| m.0 == mode).map_or("", |m| m.1);
                let ink = if self.previews.light { Color32::from_gray(0x60) } else { Color32::from_gray(0xA8) };
                ui.painter().text(pos2(rect.center().x, rect.bottom() - 14.0), Align2::CENTER_CENTER, name, text(11.5), ink);
                if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    let mode = if chosen { Mode::Auto } else { mode };
                    self.cfg.set_display(id, Display { mode, ..display });
                }
            }
        });
    }

    /// Pilihan gaya, masing-masing dengan pratinjau isinya yang sekarang.
    fn style_tiles(&mut self, ui: &mut Ui, index: usize) {
        section(ui, "Gaya");
        let p = Palette::of(ui);
        let (id, current) = (self.modules[index].id(), self.modules[index].style(&self.cfg));
        let gap = 10.0;
        let width = (ui.available_width() - 2.0 * gap) / 3.0;
        for chunk in self.modules[index].styles().chunks(3) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for &(key, name) in chunk {
                    let (rect, response) = ui.allocate_exact_size(vec2(width, 90.0), Sense::click());
                    let chosen = key == current;
                    let ink = if chosen || response.hovered() { p.accent } else { p.line };
                    ui.painter().rect_filled(rect, 10.0, p.card);
                    ui.painter().rect_stroke(rect, 10.0, Stroke::new(if chosen { 2.0_f32 } else { 1.0 }, ink), StrokeKind::Inside);
                    let top = Rect::from_min_size(rect.min + vec2(7.0, 7.0), vec2(width - 14.0, 54.0));
                    ui.painter().rect_filled(top, 7.0, taskbar_color(self.previews.light));
                    let mut cfg = self.cfg.clone();
                    self.modules[index].set_style(key, &mut cfg);
                    // Tanpa tanggal, semua gaya hitung mundur akan terlihat sama.
                    if parse_date(&cfg.countdown.date).is_none() {
                        (cfg.countdown.title, cfg.countdown.date) = ("Liburan".into(), date_text(today() + 30));
                    }
                    let mut elements = self.sample_with(&cfg, index, Detail::Full);
                    if let [Element::Timer(timer)] = elements.as_mut_slice() {
                        // Contohnya dibuat sedang berjalan supaya bedanya kelihatan.
                        if !timer.running {
                            (timer.running, timer.glyph, timer.level, timer.time) = (true, glyph("pomodoro"), 0.7, "17:30".into());
                        }
                    }
                    self.draw_preview(ui, &format!("style-{id}-{key}"), &elements, top.shrink2(vec2(4.0, 2.0)), 1.0);
                    let at = pos2(rect.center().x, rect.bottom() - 15.0);
                    ui.painter().text(at, Align2::CENTER_CENTER, name, text(12.5), p.text);
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.modules[index].set_style(key, &mut self.cfg);
                    }
                }
            });
        }
    }

    /// Daftar isi sebuah laci atau gabungan, yang bisa dinyalakan dan diurutkan.
    fn contents(&mut self, ui: &mut Ui, container: &'static str, candidates: &[&'static str]) {
        let items = self.cfg.group(container).items.clone();
        let mut order: Vec<&'static str> = items.iter().filter_map(|i| candidates.iter().copied().find(|id| id == i)).collect();
        let inside = order.len();
        order.extend(candidates.iter().filter(|id| !items.iter().any(|i| i == *id)));
        let (mut toggled, mut raised) = (None, None);
        card(ui, |ui| {
            for (k, id) in order.iter().enumerate() {
                let name = self.modules.iter().find(|m| m.id() == *id).map_or("", |m| m.name());
                row(ui, name, "", |ui| {
                    let mut on = k < inside;
                    ui.push_id(id, |ui| {
                        if switch(ui, &mut on).changed() {
                            toggled = Some((*id, on));
                        }
                        if k > 0 && k < inside && icon_button(ui, '\u{E74A}', "Naikkan") {
                            raised = Some(k);
                        }
                    });
                });
            }
        });
        if let Some(k) = raised {
            let group = self.cfg.group_mut(container);
            group.items.retain(|item| order.contains(&item.as_str()));
            group.items.swap(k, k - 1);
        }
        if let Some((id, on)) = toggled {
            self.cfg.put(id, on.then_some(container));
        }
        if inside > 0 && button(ui, "Kembalikan semua ke taskbar") {
            self.cfg.dissolve(container);
        }
        section(ui, "Cara buka");
        card(ui, |ui| {
            row(ui, "Buka saat mouse diarahkan", "Kalau mati, terbuka dengan klik", |ui| {
                switch(ui, &mut self.cfg.group_mut(container).open_on_hover);
            });
        });
    }

    fn drawer_page(&mut self, ui: &mut Ui, id: &'static str) {
        section(ui, "Isi laci");
        note(ui, "Modul di dalam laci tidak memakan tempat di taskbar. Bisa juga diseret langsung ke atas tombol laci.");
        let all: Vec<_> = self.modules.iter().map(|m| m.id()).filter(|m| !is_drawer(m)).collect();
        self.contents(ui, id, &all);
    }

    fn system_page(&mut self, ui: &mut Ui) {
        section(ui, "Yang digabung");
        note(ui, "Klik modulnya di taskbar untuk melihat grafik, beban tiap inti, memori GPU, dan proses yang paling berat.");
        self.contents(ui, SYSTEM, &STATS);
    }

    fn prayer_page(&mut self, ui: &mut Ui) {
        section(ui, "Jadwal");
        let place = prayer::place(&self.cfg).map(|p| p.0);
        let same = "Sama dengan kota cuaca".to_string();
        card(ui, |ui| {
            let detail = place.map_or("Belum ada kota".into(), |city| format!("Sekarang memakai {city}"));
            row(ui, "Kota", &detail, |ui| {
                let names: Vec<_> = std::iter::once(same.clone()).chain(prayer::CITIES.map(|c| c.0.to_string())).collect();
                let now = if self.cfg.prayer.city.is_empty() { same.clone() } else { self.cfg.prayer.city.clone() };
                if let Some(i) = choose(ui, "prayer", &now, &names) {
                    self.cfg.prayer.city = if i == 0 { String::new() } else { names[i].clone() };
                }
            });
            row(ui, "Ingatkan saat waktunya tiba", "", |ui| {
                switch(ui, &mut self.cfg.prayer.remind);
            });
            row(ui, "Koreksi", "Kalau jadwal masjid setempat berbeda sedikit", |ui| {
                slider(ui, &mut self.cfg.prayer.adjust, -30..=30, " menit");
            });
        });
        note(ui, "Dihitung dari letak matahari dengan sudut Kementerian Agama (Subuh 20°, Isya 18°), mengikuti jam komputer ini. Bisa berbeda satu atau dua menit dari jadwal resmi.");
    }

    fn actions_page(&mut self, ui: &mut Ui) {
        section(ui, "Tombol");
        let mut toggled = None;
        card(ui, |ui| {
            for ((id, name, ..), k) in actions::ACTIONS.into_iter().zip(0..) {
                row(ui, name, "", |ui| {
                    let mut on = self.cfg.actions.items.iter().any(|i| i == id);
                    ui.push_id(id, |ui| {
                        if switch(ui, &mut on).changed() {
                            toggled = Some(k);
                        }
                    });
                });
            }
        });
        if let Some(k) = toggled {
            actions::toggle(&mut self.cfg.actions, k);
        }
        section(ui, "Pintasan sendiri");
        note(ui, "Isi dengan alamat web, folder, atau program. Contoh: https://github.com atau D:\\Kerja.");
        let mut removed = None;
        card(ui, |ui| {
            ui.add_space(6.0);
            for (link, k) in self.cfg.actions.links.iter_mut().zip(0..) {
                ui.push_id(k, |ui| {
                    ui.allocate_ui_with_layout(vec2(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, '\u{E74D}', "Hapus") {
                            removed = Some(k);
                        }
                        let width = (ui.available_width() - 160.0).max(80.0);
                        field(ui, &mut link.target, "Alamat atau program", width);
                        field(ui, &mut link.name, "Nama", 130.0);
                    });
                });
            }
            if button(ui, "Tambah pintasan") {
                self.cfg.actions.links.push(Link::default());
            }
            ui.add_space(6.0);
        });
        if let Some(k) = removed {
            self.cfg.actions.links.remove(k);
        }
    }

    fn gauge_page(&mut self, ui: &mut Ui, index: usize, id: &'static str) {
        match id {
            "gpu" | "gpu_temp" => {
                let choices: Vec<_> = self.modules[index]
                    .menu(&self.cfg)
                    .into_iter()
                    .filter(|entry| entry.group == "GPU yang dipantau")
                    .collect();
                if choices.len() > 1 {
                    section(ui, "Sumber");
                    card(ui, |ui| {
                        row(ui, "GPU yang dipantau", "Berlaku untuk pemakaian dan suhu", |ui| {
                            let names: Vec<_> = choices.iter().map(|c| c.label.clone()).collect();
                            let now = choices.iter().find(|c| c.checked).map_or("", |c| &c.label);
                            if let Some(i) = choose(ui, "gpu", now, &names) {
                                self.modules[index].menu_click(choices[i].id, &mut self.cfg);
                            }
                        });
                    });
                }
            }
            "disk" => {
                section(ui, "Sumber");
                card(ui, |ui| {
                    row(ui, "Drive", "", |ui| {
                        let drives = stats::drives();
                        let names: Vec<_> = drives.iter().map(|d| format!("Drive {d}:")).collect();
                        let now = format!("Drive {}:", self.cfg.disk.drive);
                        if let Some(i) = choose(ui, "drive", &now, &names) {
                            self.cfg.disk.drive = drives[i].clone();
                        }
                    });
                });
            }
            "fan" => {
                section(ui, "Kipas");
                card(ui, |ui| {
                    row(ui, "Kipas yang dibaca", "", |ui| {
                        let options = [(FanSource::Fastest, "Tercepat"), (FanSource::Cpu, "CPU"), (FanSource::Gpu, "GPU")];
                        segmented(ui, &mut self.cfg.fan.source, &options);
                    });
                    row(ui, "Animasi putaran", "Makin tinggi RPM, makin cepat berputar", |ui| {
                        switch(ui, &mut self.cfg.fan.animate);
                    });
                });
            }
            _ => {}
        }

        section(ui, "Warna dan label");
        let mut look = self.cfg.look(id);
        card(ui, |ui| {
            row(ui, "Warna", if id == "fan" { "" } else { "A berarti otomatis, mengikuti beban" }, |ui| {
                color_row(ui, &mut look.color, &stats::COLORS);
            });
            row(ui, "Tampilkan label", "", |ui| {
                switch(ui, &mut look.label);
            });
            row(ui, "Latar kartu", "", |ui| {
                switch(ui, &mut look.card);
            });
        });
        if look != self.cfg.look(id) {
            self.cfg.looks.insert(id.into(), look.clone());
        }
        ui.horizontal(|ui| {
            if button(ui, "Pakai gaya ini di semua indikator") {
                for other in stats::LOOK_IDS {
                    self.cfg.looks.insert(other.into(), look.clone());
                }
            }
            if button(ui, "Kembalikan gaya bawaan") {
                self.cfg.looks.remove(id);
            }
        });

        if let Some((start, range, unit)) = alert_range(id) {
            section(ui, "Peringatan");
            let mut on = self.cfg.alerts.contains_key(id);
            card(ui, |ui| {
                let detail = if id == "battery" { "Notifikasi saat baterai hampir habis" } else { "Notifikasi saat nilainya terlalu tinggi" };
                row(ui, "Beri tahu saya", detail, |ui| {
                    if switch(ui, &mut on).changed() {
                        if on {
                            self.cfg.alerts.insert(id.into(), start);
                        } else {
                            self.cfg.alerts.remove(id);
                        }
                    }
                });
                if let Some(limit) = self.cfg.alerts.get_mut(id) {
                    row(ui, "Batas", "", |ui| {
                        slider(ui, limit, range, unit);
                    });
                }
            });
        }
    }

    fn weather_page(&mut self, ui: &mut Ui) {
        let p = Palette::of(ui);
        let mut chosen = self.search.finish();
        section(ui, "Kota");
        card(ui, |ui| {
            let city = self.cfg.weather.city.clone();
            let title = if city.is_empty() { "Belum ada kota" } else { &city };
            row(ui, title, "Nama kota dikirim ke Open-Meteo untuk mengambil cuaca", |ui| {
                let go = primary(ui, "Cari");
                let input = field(ui, &mut self.search.query, "Cari kota…", 180.0);
                let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if go || enter {
                    let query = self.search.query.clone();
                    self.search.start(&query, false);
                }
            });
            for (place, i) in self.search.results.iter().zip(0..) {
                row(ui, &place.name, &place.region, |ui| {
                    ui.push_id(i, |ui| {
                        if button(ui, "Pilih") {
                            chosen = Some(place.clone());
                        }
                    });
                });
            }
        });
        if !self.search.message.is_empty() {
            note(ui, self.search.message);
        }
        let mut quick = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("Cepat:").font(text(12.5)).color(p.dim));
            for city in QUICK_CITIES {
                if button(ui, city) {
                    quick = Some(city);
                }
            }
        });
        if let Some(city) = quick {
            self.search.start(city, true);
        }
        if let Some(place) = chosen {
            self.search = Search::default();
            let fahrenheit = self.cfg.weather.fahrenheit;
            self.cfg.weather =
                WeatherConfig { city: place.name, latitude: place.at.map(|a| a.0), longitude: place.at.map(|a| a.1), fahrenheit };
        }
        section(ui, "Satuan");
        card(ui, |ui| {
            row(ui, "Suhu", "", |ui| {
                segmented(ui, &mut self.cfg.weather.fahrenheit, &[(false, "Celsius"), (true, "Fahrenheit")]);
            });
        });
    }

    fn media_page(&mut self, ui: &mut Ui) {
        section(ui, "Isi kartu");
        let media = &mut self.cfg.media;
        card(ui, |ui| {
            row(ui, "Cover album", "Diganti ikon musik kalau lagunya tidak punya cover", |ui| {
                switch(ui, &mut media.cover);
            });
            row(ui, "Garis progres", "", |ui| {
                switch(ui, &mut media.progress);
            });
            row(ui, "Latar kartu", "", |ui| {
                switch(ui, &mut media.card);
            });
            row(ui, "Lebar judul", "Judul yang lebih panjang dipotong", |ui| {
                slider(ui, &mut media.max_width, 60..=400, " px");
            });
            row(ui, "Buka detail saat mouse diarahkan", "Kalau mati, detailnya terbuka dengan mengklik cover atau judul", |ui| {
                switch(ui, &mut media.open_on_hover);
            });
        });
        note(ui, "Bekerja dengan Spotify, YouTube di browser, dan pemutar lain yang muncul di kontrol media Windows.");
    }

    fn todo_page(&mut self, ui: &mut Ui) {
        section(ui, "Cara buka");
        card(ui, |ui| {
            row(ui, "Buka saat mouse diarahkan", "Kalau mati, daftarnya terbuka dengan klik", |ui| {
                switch(ui, &mut self.cfg.todo.open_on_hover);
            });
            row(ui, "Tampilkan tugas berikutnya", "Kalau mati, taskbar hanya menampilkan jumlahnya", |ui| {
                switch(ui, &mut self.cfg.todo.show_next);
            });
        });

        ui.add_space(8.0);
        let labels = [
            (false, format!("To-do ({})", self.book.open_tasks())),
            (true, format!("Catatan ({})", self.book.notes.len())),
        ];
        let tabs = labels.each_ref().map(|(tab, label)| (*tab, label.as_str()));
        if segmented(ui, &mut self.notes_tab, &tabs) {
            self.draft.clear();
        }
        let notes = self.notes_tab;
        let mut changed = false;
        card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
                let add = primary(ui, "Tambah");
                let hint = if notes { "Catatan baru…" } else { "Tugas baru…" };
                let width = ui.available_width();
                let input = field(ui, &mut self.draft, hint, width);
                let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (add || enter) && !self.draft.trim().is_empty() {
                    let entry = std::mem::take(&mut self.draft).trim().to_string();
                    if notes {
                        self.book.notes.insert(0, entry);
                    } else {
                        self.book.add_task(&entry);
                    }
                    changed = true;
                    input.request_focus();
                }
            });
            changed |= if notes { edit_notes(ui, &mut self.book.notes) } else { self.edit_tasks(ui) };
            ui.add_space(6.0);
        });
        if !notes && self.book.open_tasks() < self.book.tasks.len() && button(ui, "Bersihkan yang selesai") {
            self.book.clear_done();
            changed = true;
        }
        if changed {
            self.save_book();
        }
    }

    fn edit_tasks(&mut self, ui: &mut Ui) -> bool {
        let p = Palette::of(ui);
        let (mut toggle, mut remove, mut raise, mut changed) = (None, None, None, false);
        let open = self.book.open_tasks();
        for (i, Task { text: entry, done }) in self.book.tasks.iter_mut().enumerate() {
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_button(ui, '\u{E74D}', "Hapus") {
                    remove = Some(i);
                }
                if i > 0 && i < open && icon_button(ui, '\u{E74A}', "Naikkan") {
                    raise = Some(i);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                    if *done {
                        ui.painter().circle_filled(rect.center(), 8.5, p.accent);
                        let ink = if p.dark { p.side } else { Color32::WHITE };
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, '\u{E73E}', icon(10.0), ink);
                    } else {
                        let ink = if response.hovered() { p.accent } else { p.dim };
                        ui.painter().circle_stroke(rect.center(), 8.0, Stroke::new(1.4_f32, ink));
                    }
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        toggle = Some(i);
                    }
                    let ink = if *done { p.dim } else { p.text };
                    let field = TextEdit::singleline(entry).frame(false).text_color(ink).desired_width(f32::INFINITY);
                    changed |= ui.add(field).changed();
                });
            });
        }
        if let Some(i) = raise {
            self.book.tasks.swap(i, i - 1);
        }
        if let Some(i) = toggle {
            self.book.toggle_task(i);
        }
        if let Some(i) = remove {
            self.book.tasks.remove(i);
        }
        changed || raise.or(toggle).or(remove).is_some()
    }

    fn pomodoro_page(&mut self, ui: &mut Ui) {
        let p = &mut self.cfg.pomodoro;
        section(ui, "Durasi");
        card(ui, |ui| {
            row(ui, "Fokus", "", |ui| {
                slider(ui, &mut p.focus_minutes, 1..=120, " menit");
            });
            row(ui, "Istirahat pendek", "", |ui| {
                slider(ui, &mut p.short_break_minutes, 1..=60, " menit");
            });
            row(ui, "Istirahat panjang", "", |ui| {
                slider(ui, &mut p.long_break_minutes, 1..=120, " menit");
            });
            row(ui, "Ronde", "Jumlah sesi fokus sebelum istirahat panjang", |ui| {
                slider(ui, &mut p.rounds, 1..=8, "");
            });
            row(ui, "Lanjut otomatis", "Fase berikutnya berjalan tanpa diklik", |ui| {
                switch(ui, &mut p.auto_start);
            });
        });

        section(ui, "Suara");
        card(ui, |ui| {
            row(ui, "Bunyi saat berganti fase", "Nadanya turun untuk istirahat, naik untuk kembali fokus", |ui| {
                switch(ui, &mut p.sound);
            });
            if p.sound {
                row(ui, "Jenis bunyi", "", |ui| {
                    segmented(ui, &mut p.chime, &[(Chime::Bell, "Lonceng"), (Chime::Soft, "Lembut"), (Chime::Digital, "Digital")]);
                });
                row(ui, "Volume", "", |ui| {
                    slider(ui, &mut p.volume, 0..=100, "%");
                });
                row(ui, "Coba dengarkan", "", |ui| {
                    if button(ui, "Kembali fokus") {
                        sound::play(p, Event::Focus);
                    }
                    if button(ui, "Istirahat") {
                        sound::play(p, Event::Break);
                    }
                });
            }
        });

        section(ui, "Warna");
        card(ui, |ui| {
            let choices = &stats::COLORS[1..];
            row(ui, "Fokus", "", |ui| {
                ui.push_id("focus", |ui| color_row(ui, &mut p.focus_color, choices));
            });
            row(ui, "Istirahat", "", |ui| {
                ui.push_id("break", |ui| color_row(ui, &mut p.break_color, choices));
            });
        });

        section(ui, "Fokus 7 hari terakhir");
        let days = self.history.recent(7);
        let total: u32 = days.iter().map(|d| d.1).sum();
        card(ui, |ui| {
            ui.add_space(10.0);
            let (hours, minutes) = (total / 60, total % 60);
            let sum = if hours > 0 { format!("{hours} jam {minutes} menit") } else { format!("{minutes} menit") };
            let ink = Palette::of(ui).dim;
            ui.label(egui::RichText::new(format!("Total {sum}, angka dalam menit")).font(text(12.5)).color(ink));
            let last = today();
            let data: Vec<_> = days
                .into_iter()
                .map(|(day, minutes)| {
                    let label = if day == last { "Hari ini".into() } else { weekday(day).to_string() };
                    (label, format!("{}: {minutes} menit", long_date(day)), minutes as f32)
                })
                .collect();
            bars(ui, &data, 130.0);
            ui.add_space(8.0);
        });
    }

    fn countdown_page(&mut self, ui: &mut Ui) {
        section(ui, "Tujuan");
        let goal = &mut self.cfg.countdown;
        let now = today();
        card(ui, |ui| {
            row(ui, "Nama", "", |ui| {
                field(ui, &mut goal.title, "Misalnya: Liburan", 240.0);
            });
            let day = parse_date(&goal.date);
            let detail = day.map_or("Tanggalnya belum dipilih".into(), |d| format!("{} ({})", long_date(d), countdown::describe(d - now)));
            row(ui, "Tanggal", &detail, |ui| {
                let (mut y, mut m, mut d) = crate::store::civil_from_days(day.unwrap_or(now));
                let before = (y, m, d);
                ui.add(egui::DragValue::new(&mut y).range(2020..=2100).custom_formatter(|n, _| format!("{n:.0}")));
                let names: Vec<_> = (1..=12).map(|m| month(m).to_string()).collect();
                if let Some(i) = choose(ui, "month", month(m), &names) {
                    m = i as i64 + 1;
                }
                ui.add(egui::DragValue::new(&mut d).range(1..=31));
                if (y, m, d) != before || day.is_none() && button(ui, "Hari ini") {
                    // Tanggal 31 di bulan yang lebih pendek mundur ke hari terakhirnya.
                    let valid = (28..=d.max(28)).rev().map(|last| d.min(last));
                    let found = valid.filter_map(|d| parse_date(&format!("{y:04}-{m:02}-{d:02}"))).next();
                    goal.date = date_text(found.unwrap_or(now));
                }
            });
        });
        if !goal.date.is_empty() && button(ui, "Kosongkan") {
            *goal = Default::default();
        }
    }
}

fn month(m: i64) -> &'static str {
    crate::store::MONTHS[m as usize - 1]
}

fn edit_notes(ui: &mut Ui, notes: &mut Vec<String>) -> bool {
    let (mut remove, mut changed) = (None, false);
    for (i, entry) in notes.iter_mut().enumerate() {
        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if icon_button(ui, '\u{E74D}', "Hapus") {
                remove = Some(i);
            }
            if icon_button(ui, '\u{E8C8}', "Salin") {
                platform::set_clipboard(entry);
            }
            let width = ui.available_width() - 4.0;
            changed |= ui.add(TextEdit::multiline(entry).desired_rows(1).desired_width(width).margin(vec2(10.0, 7.0))).changed();
        });
    }
    if let Some(i) = remove {
        notes.remove(i);
    }
    changed || remove.is_some()
}

fn example(label: &str, level: f32, look: &Look) -> Element {
    Element::Gauge {
        label: label.into(),
        value: format!("{:.0}%", level * 100.0),
        widest: "100%",
        level,
        heat: level,
        history: (0..30).map(|i| (level + (i as f32 * 0.7).sin() * 0.2).clamp(0.05, 1.0)).collect(),
        look: look.clone(),
        tile: false,
        action: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_gauge_with_an_alert_has_a_sane_start() {
        for id in stats::LOOK_IDS {
            if let Some((start, range, _)) = alert_range(id) {
                assert!(range.contains(&start), "{id}");
            }
        }
        assert!(alert_range("fan").is_none());
    }
}
