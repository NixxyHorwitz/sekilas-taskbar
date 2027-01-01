//! Pratinjau modul, digambar dengan mesin yang sama persis dengan taskbar.

use crate::canvas::Canvas;
use crate::modules::Element;
use crate::paint::Coat;
use crate::render::Theme;
use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions, Vec2, vec2};
use std::collections::HashMap;

/// Tinggi taskbar pada skala 100%.
pub const BAR: f32 = 48.0;

struct Shown {
    elements: Vec<Element>,
    coat: Coat,
    dpi: u32,
    light: bool,
    width: i32,
    zoom: f32,
    texture: TextureHandle,
    pixels: Vec2,
}

pub struct Previews {
    canvas: Canvas,
    themes: HashMap<u32, Theme>,
    shown: HashMap<String, Shown>,
    pub light: bool,
    /// Posisi putaran kipas.
    pub turn: f32,
}

impl Previews {
    pub fn new(light: bool) -> Option<Self> {
        Some(Self {
            canvas: Canvas::new(8, 8)?,
            themes: HashMap::new(),
            shown: HashMap::new(),
            light,
            turn: 0.0,
        })
    }

    pub fn theme(&mut self, dpi: u32) -> &mut Theme {
        let light = self.light;
        let theme = self.themes.entry(dpi).or_insert_with(|| Theme::new(dpi, light));
        if !theme.matches(dpi, light) {
            *theme = Theme::new(dpi, light);
        }
        theme
    }

    /// Tekstur modul dan ukurannya dalam piksel. `zoom` adalah ukuran modul pilihan pengguna,
    /// dan `key` membedakan pratinjau yang tampil bersamaan.
    pub fn widget(&mut self, ctx: &Context, key: &str, elements: &[Element], coat: &Coat, (dpi, zoom): (u32, f32), width: Option<i32>) -> Option<(TextureHandle, Vec2)> {
        let width = width.unwrap_or_else(|| self.theme(dpi).widths(elements, zoom).ideal);
        let moving = elements.iter().any(|e| e.spin().is_some());
        let light = self.light;
        if let Some(old) = self.shown.get(key) {
            if !moving && old.dpi == dpi && old.zoom == zoom && old.width == width && old.light == light && old.elements == elements && old.coat == *coat {
                return Some((old.texture.clone(), old.pixels));
            }
        }
        let turn = self.turn;
        self.theme(dpi).turn = turn;
        let theme = &self.themes[&dpi];
        let size = (width, theme.px(BAR) as i32);
        if size.0 <= 0 {
            return None;
        }
        coat.wear(theme, &mut self.canvas);
        let painted = theme.paint(&mut self.canvas, elements, size, zoom, None);
        Coat::default().wear(theme, &mut self.canvas);
        painted?;
        let pixels = self.canvas.pixels();
        let color = |p: u32| Color32::from_rgba_premultiplied((p >> 16) as u8, (p >> 8) as u8, p as u8, (p >> 24) as u8);
        let image = ColorImage::new([size.0 as usize, size.1 as usize], pixels.into_iter().map(color).collect());
        let options = TextureOptions::LINEAR;
        let texture = match self.shown.remove(key) {
            Some(mut old) => {
                old.texture.set(image, options);
                old.texture
            }
            None => ctx.load_texture(key, image, options),
        };
        let pixels = vec2(size.0 as f32, size.1 as f32);
        let elements = elements.to_vec();
        self.shown.insert(key.into(), Shown { elements, coat: coat.clone(), dpi, light, width, zoom, texture: texture.clone(), pixels });
        Some((texture, pixels))
    }
}
