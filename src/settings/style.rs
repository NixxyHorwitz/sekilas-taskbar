//! Warna, huruf, dan komponen kecil untuk jendela pengaturan.

use crate::paint::is_bright;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Layout, Margin,
    Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub page: Color32,
    pub side: Color32,
    pub card: Color32,
    pub line: Color32,
    /// Latar kotak isian dan tombol.
    pub field: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    pub good: Color32,
    pub bad: Color32,
}

const fn rgb(value: u32) -> Color32 {
    Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

/// Biru ikon Sekilas.
pub const BRAND: Color32 = rgb(0x1A6DFF);

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                page: rgb(0x18191E),
                side: rgb(0x121317),
                card: rgb(0x212229),
                line: rgb(0x2E3039),
                field: rgb(0x2B2D36),
                text: rgb(0xF2F3F7),
                dim: rgb(0x9DA1B0),
                accent: rgb(0x6BA5FF),
                good: rgb(0x5FD08A),
                bad: rgb(0xFF7B72),
            }
        } else {
            Self {
                dark,
                page: rgb(0xF6F7FA),
                side: rgb(0xECEEF4),
                card: rgb(0xFFFFFF),
                line: rgb(0xE0E3EC),
                field: rgb(0xEDEFF5),
                text: rgb(0x1B1D26),
                dim: rgb(0x5F6475),
                accent: rgb(0x1A63E6),
                good: rgb(0x1E8E4E),
                bad: rgb(0xC93A31),
            }
        }
    }

    pub fn of(ui: &Ui) -> Self {
        Self::new(ui.visuals().dark_mode)
    }
}

pub fn text(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("strong".into()))
}

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icon".into()))
}

/// Memakai huruf milik Windows, jadi tidak ada yang perlu ditanam ke exe.
pub fn install(ctx: &egui::Context) {
    let folder = std::path::PathBuf::from(std::env::var_os("windir").unwrap_or("C:\\Windows".into())).join("Fonts");
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, files: &[&str]| {
        let data = files.iter().find_map(|file| std::fs::read(folder.join(file)).ok());
        if let Some(data) = data {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
        }
        fonts.font_data.contains_key(name)
    };
    let have = [
        ("text", add("text", &["segoeui.ttf", "arial.ttf"])),
        ("semibold", add("semibold", &["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"])),
        ("glyphs", add("glyphs", &["SegoeIcons.ttf", "segmdl2.ttf"])),
        ("symbols", add("symbols", &["seguisym.ttf"])),
    ];
    let family = |order: &[&str]| -> Vec<String> {
        order.iter().filter(|name| have.iter().any(|(n, ok)| n == *name && *ok)).map(|n| n.to_string()).collect()
    };
    let plain = family(&["text", "symbols"]);
    fonts.families.insert(FontFamily::Proportional, plain.clone());
    fonts.families.insert(FontFamily::Monospace, plain);
    fonts.families.insert(FontFamily::Name("strong".into()), family(&["semibold", "text", "symbols"]));
    fonts.families.insert(FontFamily::Name("icon".into()), family(&["glyphs", "text"]));
    ctx.set_fonts(fonts);
    ctx.options_mut(|o| o.zoom_with_keyboard = false);
    for dark in [true, false] {
        let p = Palette::new(dark);
        let theme = if dark { egui::Theme::Dark } else { egui::Theme::Light };
        ctx.style_mut_of(theme, |style| {
            use egui::TextStyle::*;
            style.text_styles =
                [(Heading, strong(22.0)), (Body, text(14.0)), (Button, text(13.5)), (Small, text(12.0)), (Monospace, text(13.0))]
                    .into();
            style.spacing.item_spacing = vec2(8.0, 8.0);
            style.spacing.button_padding = vec2(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;
            style.spacing.slider_width = 190.0;
            style.spacing.slider_rail_height = 4.0;
            style.spacing.combo_width = 190.0;
            style.spacing.scroll = egui::style::ScrollStyle::floating();
            style.interaction.selectable_labels = false;
            let v = &mut style.visuals;
            v.panel_fill = p.page;
            v.window_fill = p.card;
            v.extreme_bg_color = p.field;
            v.text_edit_bg_color = Some(p.field);
            v.window_stroke = Stroke::new(1.0_f32, p.line);
            v.window_corner_radius = CornerRadius::same(10);
            v.menu_corner_radius = CornerRadius::same(8);
            v.override_text_color = Some(p.text);
            v.selection.bg_fill = p.accent.gamma_multiply(0.45);
            v.selection.stroke = Stroke::new(1.0_f32, p.accent);
            v.hyperlink_color = p.accent;
            v.slider_trailing_fill = true;
            v.handle_shape = egui::style::HandleShape::Circle;
            let hover = if dark { rgb(0x363944) } else { rgb(0xE1E4EE) };
            for (state, fill) in [
                (&mut v.widgets.inactive, p.field),
                (&mut v.widgets.hovered, hover),
                (&mut v.widgets.active, hover),
                (&mut v.widgets.open, hover),
            ] {
                state.bg_fill = fill;
                state.weak_bg_fill = fill;
                state.bg_stroke = Stroke::NONE;
                state.corner_radius = CornerRadius::same(7);
                state.fg_stroke = Stroke::new(1.0_f32, p.text);
                state.expansion = 0.0;
            }
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
        });
    }
}

pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    let p = Palette::of(ui);
    let (rect, mut response) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, ""));
    let t = ui.ctx().animate_bool_responsive(response.id, *on);
    let painter = ui.painter();
    let radius = rect.height() / 2.0;
    painter.rect_filled(rect, radius, p.field);
    painter.rect_stroke(rect, radius, Stroke::new(1.0_f32, p.dim.gamma_multiply(0.7 * (1.0 - t))), StrokeKind::Inside);
    if t > 0.0 {
        painter.rect_filled(rect, radius, p.accent.gamma_multiply(t));
    }
    let x = egui::lerp(rect.left() + radius..=rect.right() - radius, t);
    let knob = if *on { if p.dark { p.side } else { Color32::WHITE } } else { p.dim };
    let size = if response.hovered() { 7.5 } else { 6.5 };
    painter.circle_filled(pos2(x, rect.center().y), size, knob);
    if response.has_focus() {
        painter.rect_stroke(rect.expand(3.0), radius + 3.0, Stroke::new(1.5_f32, p.accent), StrokeKind::Inside);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Deretan pilihan, satu yang aktif.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = Palette::of(ui);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, label)| ui.fonts(|f| f.layout_no_wrap(label.to_string(), text(13.0), p.text).size().x) + 24.0)
        .collect();
    let size = vec2(widths.iter().sum::<f32>() + 6.0, 30.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, 8.0, p.field);
    let (mut x, mut changed) = (rect.left() + 3.0, false);
    for ((option, label), width) in options.iter().zip(widths) {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(width, 24.0));
        x += width;
        let response = ui.interact(cell, ui.id().with(("segment", *label, rect.left() as i32, rect.top() as i32)), Sense::click());
        let active = value == option;
        if active {
            ui.painter().rect_filled(cell, 6.0, p.accent);
        } else if response.hovered() {
            ui.painter().rect_filled(cell, 6.0, p.line);
        }
        let ink = if !active { p.text } else if p.dark { p.side } else { Color32::WHITE };
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, label, text(13.0), ink);
        if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !active {
            *value = *option;
            changed = true;
        }
    }
    changed
}

pub fn card(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let p = Palette::of(ui);
    egui::Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0_f32, p.line))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(16, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            contents(ui);
        });
    ui.add_space(4.0);
}

/// Satu setelan: nama dan keterangan di kiri, kontrolnya di kanan.
pub fn row(ui: &mut Ui, title: &str, detail: &str, control: impl FnOnce(&mut Ui)) {
    let p = Palette::of(ui);
    if ui.min_rect().height() > 4.0 {
        let line = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 1.0));
        ui.painter().rect_filled(line, 0.0, p.line.gamma_multiply(0.8));
    }
    let height = if detail.is_empty() { 46.0 } else { 58.0 };
    ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_height(height);
        control(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let block = if detail.is_empty() { 20.0 } else { 38.0 };
                ui.add_space((height - block) / 2.0);
                ui.add(egui::Label::new(egui::RichText::new(title).font(text(14.0))).truncate());
                if !detail.is_empty() {
                    ui.add(egui::Label::new(egui::RichText::new(detail).font(text(12.0)).color(p.dim)).truncate());
                }
            });
        });
    });
}

/// Judul bagian, dengan titik kalau isinya baru.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(10.0);
    let label = ui.label(egui::RichText::new(title).font(strong(14.0)));
    if ui.data(|d| d.get_temp::<Vec<&'static str>>(fresh_id())).is_some_and(|fresh| fresh.contains(&title)) {
        ui.painter().circle_filled(label.rect.right_center() + vec2(10.0, 1.0), 3.5, FRESH);
    }
}

/// Warna titik untuk fitur baru.
pub const FRESH: Color32 = rgb(0xFF8A3D);

fn fresh_id() -> egui::Id {
    egui::Id::new("bagian-baru")
}

/// Judul bagian yang diberi titik mulai sekarang.
pub fn mark_fresh(ctx: &egui::Context, sections: Vec<&'static str>) {
    ctx.data_mut(|d| d.insert_temp(fresh_id(), sections));
}

pub fn note(ui: &mut Ui, message: &str) {
    let p = Palette::of(ui);
    ui.label(egui::RichText::new(message).font(text(12.0)).color(p.dim));
}

pub fn button(ui: &mut Ui, label: &str) -> bool {
    ui.button(label).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Tombol utama halaman, dengan warna aksen.
pub fn primary(ui: &mut Ui, label: &str) -> bool {
    let p = Palette::of(ui);
    let ink = if p.dark { p.side } else { Color32::WHITE };
    let button = egui::Button::new(egui::RichText::new(label).font(strong(13.5)).color(ink)).fill(p.accent);
    ui.add(button).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub fn icon_button(ui: &mut Ui, glyph: char, hint: &str) -> bool {
    let p = Palette::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.field);
    }
    let ink = if response.hovered() { p.text } else { p.dim };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icon(13.0), ink);
    response.on_hover_text(hint).clicked()
}

pub fn slider<T: egui::emath::Numeric>(ui: &mut Ui, value: &mut T, range: std::ops::RangeInclusive<T>, suffix: &str) -> bool {
    let p = Palette::of(ui);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 20.0;
        ui.spacing_mut().button_padding = vec2(8.0, 1.5);
        let visuals = ui.visuals_mut();
        visuals.selection.bg_fill = p.accent;
        // Isian `inactive` juga dipakai untuk rel, jadi gagangnya dibedakan lewat garis tepi.
        visuals.widgets.inactive.bg_fill = if p.dark { rgb(0x3A3D49) } else { rgb(0xD3D7E3) };
        visuals.widgets.hovered.bg_fill = p.accent;
        visuals.widgets.active.bg_fill = p.accent;
        for state in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active] {
            state.fg_stroke = Stroke::new(2.0_f32, p.accent);
        }
        ui.add(egui::Slider::new(value, range).suffix(suffix)).changed()
    })
    .inner
}

/// Kolom isian satu baris dengan petunjuk yang redup.
pub fn field(ui: &mut Ui, value: &mut String, hint: &str, width: f32) -> Response {
    let hint = egui::RichText::new(hint).color(Palette::of(ui).dim);
    ui.add(egui::TextEdit::singleline(value).hint_text(hint).desired_width(width).margin(vec2(10.0, 7.0)))
}

/// Deretan warna siap pakai, ditambah pemilih warna bebas. `usual` adalah warna bawaannya, kalau tetap.
pub fn color_row(ui: &mut Ui, value: &mut String, choices: &[(&str, &str)], usual: Option<u32>) {
    let p = Palette::of(ui);
    let current = crate::config::parse_color(value);
    let mut custom = current.or(usual).map_or([139, 155, 255], |c| [(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    // Tata letaknya dari kanan, jadi pemilih bebas ditaruh lebih dulu.
    ui.spacing_mut().interact_size = vec2(34.0, 22.0);
    if ui.color_edit_button_srgb(&mut custom).on_hover_text("Warna bebas").changed() {
        *value = format!("#{:02X}{:02X}{:02X}", custom[0], custom[1], custom[2]);
    }
    ui.spacing_mut().item_spacing.x = 4.0;
    for (code, name) in choices.iter().rev() {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
        let centre = rect.center();
        match crate::config::parse_color(code) {
            Some(color) => {
                ui.painter().circle_filled(centre, 9.0, rgb(color));
                ui.painter().circle_stroke(centre, 9.0, Stroke::new(1.0_f32, p.line));
            }
            None => {
                let ink = match usual {
                    Some(color) if is_bright(color) => Color32::BLACK,
                    Some(_) => Color32::WHITE,
                    None => p.text,
                };
                ui.painter().circle_filled(centre, 9.0, usual.map_or(p.field, rgb));
                ui.painter().circle_stroke(centre, 9.0, Stroke::new(1.0_f32, p.line));
                ui.painter().text(centre, Align2::CENTER_CENTER, "A", strong(10.0), ink);
            }
        }
        if value.eq_ignore_ascii_case(code) {
            ui.painter().circle_stroke(centre, 12.0, Stroke::new(2.0_f32, p.accent));
        }
        if response.on_hover_text(*name).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *value = code.to_string();
        }
    }
}

/// Grafik batang satu seri. Isinya (label, keterangan saat ditunjuk, nilai).
pub fn bars(ui: &mut Ui, data: &[(String, String, f32)], height: f32) {
    let p = Palette::of(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let plot = Rect::from_min_max(rect.min + vec2(0.0, 20.0), rect.max - vec2(0.0, 22.0));
    let peak = data.iter().map(|d| d.2).fold(0.0, f32::max);
    let painter = ui.painter();
    painter.hline(plot.x_range(), plot.bottom(), Stroke::new(1.0_f32, p.line));
    let slot = plot.width() / data.len() as f32;
    let top = data.iter().position(|d| d.2 == peak && peak > 0.0);
    for (i, (label, detail, value)) in data.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(plot.left() + slot * i as f32, rect.top()), vec2(slot, rect.height()));
        let response = ui.interact(cell, ui.id().with(("bar", i)), Sense::hover());
        let width = (slot * 0.5).min(30.0);
        let tall = if peak > 0.0 { plot.height() * value / peak } else { 0.0 };
        if tall > 0.0 {
            let bar = Rect::from_min_max(
                pos2(cell.center().x - width / 2.0, plot.bottom() - tall.max(3.0)),
                pos2(cell.center().x + width / 2.0, plot.bottom()),
            );
            let color = if response.hovered() { p.accent } else { p.accent.gamma_multiply(0.82) };
            ui.painter().rect_filled(bar, CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, color);
            // Cukup yang tertinggi dan yang sedang ditunjuk yang diberi angka.
            if Some(i) == top || response.hovered() {
                let at: Pos2 = bar.center_top() - vec2(0.0, 3.0);
                ui.painter().text(at, Align2::CENTER_BOTTOM, format!("{value:.0}"), text(12.0), p.text);
            }
        }
        let last = i + 1 == data.len();
        let ink = if last { p.text } else { p.dim };
        ui.painter().text(cell.center_bottom(), Align2::CENTER_BOTTOM, label, text(12.0), ink);
        response.on_hover_text(detail);
    }
}
