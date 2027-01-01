//! Apa yang membuat laptop berat, dan tombol untuk menutup aplikasinya.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::modules::details::{Process, size};
use crate::modules::guard::{Kind, Trouble, Troubles, friendly, heaviest};
use crate::modules::stats::Sampler;
use crate::modules::{Module, glyph};
use crate::platform;
use crate::render::{Face, Theme};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 320.0;
const PAD: f32 = 12.0;
const TROUBLE: f32 = 46.0;
const TITLE: f32 = 28.0;
const ROW: f32 = 32.0;
const FOOTER: f32 = 36.0;
const MOST: usize = 6;

const TASK_MANAGER: u32 = 1;
const STORAGE: u32 = 2;
const BY_MEMORY: u32 = 3;
const BY_CPU: u32 = 4;
/// Menutup aplikasi di baris `aksi - CLOSE`.
const CLOSE: u32 = 100;
/// Tombol tutup harus ditekan lagi dalam waktu ini.
const SURE: Duration = Duration::from_secs(4);

struct Row {
    app: Process,
    /// Punya jendela yang bisa diminta tutup.
    closable: bool,
}

pub struct GuardPanel {
    sampler: Arc<Sampler>,
    troubles: Troubles,
    shown: Vec<Trouble>,
    rows: Vec<Row>,
    /// Jumlah baris terbanyak yang pernah tampil, supaya tingginya tidak naik turun.
    room: usize,
    by_memory: bool,
    /// Aplikasi yang tombol tutupnya baru ditekan sekali.
    asked: Option<(String, Instant)>,
    /// Aplikasi yang sudah diminta tutup.
    told: Vec<String>,
}

impl GuardPanel {
    pub fn new(sampler: Arc<Sampler>, troubles: Troubles) -> Self {
        sampler.watch();
        let shown = troubles.lock().unwrap().clone();
        let by_memory = shown.first().is_none_or(|t| t.kind != Kind::Processor);
        Self { sampler, troubles, shown, rows: Vec::new(), room: 1, by_memory, asked: None, told: Vec::new() }
    }

    #[cfg(test)]
    pub fn example(sampler: Arc<Sampler>, apps: &[Process]) -> Self {
        let mut panel = Self::new(sampler, Troubles::default());
        panel.shown = vec![Trouble::example()];
        panel.fill(apps, &["chrome", "code", "discord", "spotify"].map(String::from));
        panel.asked = Some(("code".into(), Instant::now()));
        panel
    }

    fn sure(&self, name: &str) -> bool {
        self.asked.as_ref().is_some_and(|(app, at)| app == name && at.elapsed() < SURE)
    }

    fn fill(&mut self, processes: &[Process], open: &[String]) {
        let apps = heaviest(processes, self.by_memory, MOST).into_iter();
        self.rows = apps.map(|app| Row { closable: open.contains(&app.name.to_lowercase()), app }).collect();
        self.room = self.room.max(self.rows.len());
    }

    fn reload(&mut self) {
        let details = self.sampler.details.lock().unwrap().clone();
        if let Some(details) = details {
            self.fill(&details.processes, &platform::open_apps());
        }
    }

    fn top(&self) -> f32 {
        8.0 + self.shown.len().max(1) as f32 * TROUBLE
    }

    fn paint_trouble(&self, p: &mut Painter, a: Area, trouble: Option<&Trouble>) {
        let theme = p.theme;
        let (color, glyph, title, text) = match trouble {
            Some(trouble) => (0xFFD9_7A1E, '\u{E7BA}', trouble.title.as_str(), trouble.advice()),
            None => (0xFF1F_9D72, glyph("guard"), "Laptop aman", "Tidak ada yang berlebihan".into()),
        };
        p.canvas.fill(a, p.px(8.0), color & 0x2EFF_FFFF);
        let badge = Area::new(a.x + p.px(9.0), a.y + p.px(7.0), p.px(26.0), p.px(26.0));
        p.canvas.fill(badge, p.px(7.0), color);
        p.icon(glyph, 14.0, badge, p.canvas.on(color));
        let left = badge.x + badge.w + p.px(10.0);
        let line = Area::new(left, a.y + p.px(4.0), a.x + a.w - left - p.px(8.0), p.px(17.0));
        p.text((Face::Strong, 13.0), title, line, theme.ink(0xFF), DT_LEFT);
        p.text((Face::Text, 11.5), &text, Area { y: line.y + p.px(16.0), h: p.px(15.0), ..line }, theme.ink(0xB0), DT_LEFT);
    }
}

impl Panel for GuardPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height = self.top() + TITLE + self.room as f32 * ROW + FOOTER;
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), frame.y, frame.w - p.px(2.0 * PAD), p.px(20.0));
        let box_at = |k: usize| Area::new(frame.x + p.px(8.0), frame.y + p.px(8.0 + TROUBLE * k as f32), frame.w - p.px(16.0), p.px(TROUBLE - 6.0));
        let boxes: Vec<_> = (0..self.shown.len().max(1)).map(box_at).collect();
        for (k, a) in boxes.into_iter().enumerate() {
            self.paint_trouble(p, a, self.shown.get(k));
        }
        let title = Area { y: frame.y + p.px(self.top() + 4.0), ..column };
        p.text((Face::Strong, 12.5), "Paling berat", title, theme.ink(0xF0), DT_LEFT);
        // Mengganti urutan: menurut RAM atau menurut prosesor.
        for (text, action, on, k) in [("RAM", BY_MEMORY, self.by_memory, 1.0), ("CPU", BY_CPU, !self.by_memory, 0.0)] {
            let width = p.px(40.0);
            let tab = Area { x: title.x + title.w - width * (k + 1.0), w: width, ..title };
            if on {
                p.canvas.fill(tab, p.px(5.0), theme.ink(0x1C));
            }
            p.button(text, tab, theme.ink(if on { 0xFF } else { 0x98 }), action);
        }
        let list = frame.y + p.px(self.top() + TITLE);
        if self.rows.is_empty() {
            p.text((Face::Text, 12.0), "Membaca aplikasi…", Area { y: list, h: p.px(ROW), ..column }, theme.ink(0x98), DT_CENTER);
        }
        for (k, Row { app, closable }) in self.rows.iter().enumerate() {
            let row = Area { y: list + p.px(ROW * k as f32), h: p.px(ROW), ..column };
            let button = Area::new(row.x + row.w - p.px(58.0), row.y + p.px(4.0), p.px(58.0), p.px(ROW - 8.0));
            let value = if self.by_memory { size(app.memory) } else { format!("{:.0}%", app.cpu) };
            let number = Area { x: button.x - p.px(74.0), w: p.px(68.0), ..row };
            p.text((Face::Text, 12.5), &friendly(&app.name), Area { w: number.x - row.x - p.px(4.0), ..row }, theme.ink(0xE8), DT_LEFT);
            p.text((Face::Strong, 12.5), &value, number, theme.ink(0xFF), DT_RIGHT);
            if self.told.contains(&app.name) {
                p.text((Face::Text, 11.5), "Diminta", button, theme.ink(0x80), DT_CENTER);
            } else if *closable {
                let sure = self.sure(&app.name);
                p.canvas.fill(button, p.px(6.0), if sure { 0xFFC4_3B2E } else { theme.ink(0x14) });
                let ink = if sure { 0xFFFFFFFF } else { theme.ink(0xE0) };
                p.button(if sure { "Yakin?" } else { "Tutup" }, button, ink, CLOSE + k as u32);
            }
        }
        let accent = p.accent();
        let row = Area { y: frame.y + frame.h - p.px(FOOTER - 6.0), h: p.px(24.0), ..column };
        p.button("Task Manager", Area { x: row.x - p.px(6.0), w: p.px(94.0), ..row }, accent, TASK_MANAGER);
        p.button("Bereskan disk", Area { x: row.x + row.w - p.px(90.0), w: p.px(96.0), ..row }, accent, STORAGE);
    }

    fn click(&mut self, action: u32) -> Response {
        match action {
            TASK_MANAGER => platform::open("taskmgr.exe", ""),
            STORAGE => platform::open("ms-settings:storagesense", ""),
            BY_MEMORY | BY_CPU => {
                self.by_memory = action == BY_MEMORY;
                self.asked = None;
                self.reload();
                return Response::Stay;
            }
            _ => {
                let Some(row) = self.rows.get(action.saturating_sub(CLOSE) as usize) else { return Response::Stay };
                let name = row.app.name.clone();
                if self.sure(&name) {
                    // Sama dengan menekan X di jendelanya, jadi pekerjaan yang belum disimpan tetap ditanyakan.
                    platform::close_app(&name);
                    self.told.push(name);
                    self.asked = None;
                } else {
                    self.asked = Some((name, Instant::now()));
                }
                return Response::Stay;
            }
        }
        Response::Close
    }

    fn refresh(&mut self, _modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        self.sampler.watch();
        self.shown = self.troubles.lock().unwrap().clone();
        // Selama menunggu jawaban "Yakin?", urutannya tidak boleh berubah di bawah mouse.
        if self.asked.as_ref().is_some_and(|(_, at)| at.elapsed() < SURE) {
            return true;
        }
        self.asked = None;
        self.reload();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::tests::render;

    #[test]
    fn closing_an_app_asks_first() {
        let cfg = Config { modules: Vec::new(), ..Config::default() };
        let mut panel = GuardPanel::new(Sampler::start(&cfg), Troubles::default());
        let app = |name: &str, memory: u64| Process { name: name.into(), cpu: 1.0, memory: memory << 20, count: 1 };
        // Nama karangan, jadi tidak ada aplikasi sungguhan yang tertutup.
        panel.fill(&[app("svchost", 900), app("aplikasi-karangan-a", 500), app("aplikasi-karangan-b", 700)], &["aplikasi-karangan-a".into()]);
        let closes = |panel: &mut GuardPanel| render(panel, None).0.iter().filter(|h| h.1 >= CLOSE).map(|h| h.1).collect::<Vec<_>>();
        assert_eq!(closes(&mut panel), [CLOSE + 1]);
        panel.click(CLOSE + 1);
        assert!(panel.told.is_empty() && panel.sure("aplikasi-karangan-a"));
        panel.click(CLOSE + 1);
        assert_eq!((panel.told.len(), closes(&mut panel).len()), (1, 0));
    }
}
