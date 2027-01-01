//! Rincian Pomodoro: tombolnya, tugas yang sedang difokuskan, dan fokus minggu ini.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::desk::{Desk, long_span, span};
use crate::modules::pomodoro::{COUNT, DISMISS, ID, RESET, SKIP, TOGGLE};
use crate::modules::{Detail, Element, Module, Timer};
use crate::render::{Face, Theme};
use crate::store::{History, Notebook, Task, now, today, weekday};
use std::time::{Duration, SystemTime};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 290.0;
const PAD: f32 = 14.0;
const HEAD: f32 = 74.0;
const AWAY: f32 = 62.0;
const TITLE: f32 = 26.0;
const ROW: f32 = 28.0;
const CHART: f32 = 78.0;
const MOST: usize = 5;

/// Memilih tugas di baris `aksi - TASKS`.
const TASKS: u32 = 100;
const SETTINGS: u32 = 50;

pub struct PomodoroPanel {
    desk: Desk,
    timer: Option<Timer>,
    /// Nomor modulnya, untuk meneruskan klik.
    module: usize,
    away: Option<Duration>,
    book: Notebook,
    stamp: Option<SystemTime>,
    days: Vec<(i64, u32)>,
}

impl PomodoroPanel {
    pub fn new(desk: Desk, _cfg: &Config) -> Self {
        let mut panel = Self { desk, timer: None, module: 0, away: None, book: Notebook::default(), stamp: None, days: Vec::new() };
        panel.load();
        panel
    }

    fn load(&mut self) {
        if !cfg!(test) {
            self.stamp = Notebook::modified();
            self.book = Notebook::load().unwrap_or_default();
            self.days = History::load().recent(7);
        }
    }

    #[cfg(test)]
    pub fn example(timer: Timer) -> Self {
        let mut panel = Self::new(Desk::default(), &Config::default());
        (panel.timer, panel.away) = (Some(timer), Some(Duration::from_secs(725)));
        for text in ["Kirim laporan keuangan ke pak Budi sebelum makan siang", "Beli susu", "Desain ulang halaman depan"] {
            panel.book.add_task(text);
        }
        panel.book.focus_on(0);
        panel.book.credit(6000, 4);
        panel.days = [50, 0, 125, 75, 100, 25, 60].into_iter().zip(today() - 6..).map(|(m, d)| (d, m)).collect();
        panel
    }

    /// Tugas yang bisa dipilih: yang sedang difokuskan di atas, lalu yang paling mendesak.
    fn tasks(&self) -> Vec<(usize, &Task)> {
        let now = now();
        let mut open: Vec<_> = self.book.tasks.iter().enumerate().filter(|(_, t)| !t.done).collect();
        open.sort_by_key(|(_, t)| (!t.active, t.due().filter(|d| *d <= now + 1440).unwrap_or(i64::MAX)));
        open.truncate(MOST);
        open
    }

    fn rows(&self) -> f32 {
        self.tasks().len().max(1) as f32
    }

    fn paint_head(&self, p: &mut Painter, frame: Area, timer: &Timer) {
        let theme = p.theme;
        let color = 0xFF00_0000 | timer.color;
        let time = Area::new(frame.x + p.px(PAD), frame.y + p.px(8.0), p.px(126.0), p.px(40.0));
        p.text((Face::Strong, 30.0), &timer.time, time, theme.ink(0xFF), DT_LEFT);
        let under = Area::new(time.x + p.px(1.0), frame.y + p.px(47.0), p.px(56.0), p.px(16.0));
        p.text((Face::Text, 11.5), if timer.running { timer.phase } else { "Dijeda" }, under, theme.ink(0xA8), DT_LEFT);
        for k in 0..timer.rounds {
            let centre = (under.x + p.px(56.0 + 11.0 * k as f32), under.y + under.h / 2.0);
            let ink = if k < timer.done { color } else { theme.ink(0x30) };
            p.canvas.fill(Area::circle(centre.0, centre.1, p.px(3.2)), p.px(3.2), ink);
        }
        let side = p.px(32.0);
        let mut x = frame.x + frame.w - p.px(PAD) - side;
        for (glyph, action) in [('\u{E72C}', RESET), ('\u{E893}', SKIP)] {
            let a = Area::new(x, frame.y + p.px(17.0), side, side);
            let feel = p.key(a, action);
            p.key_back(a, side / 2.0, feel);
            p.icon(glyph, feel.icon(13.0), a, theme.ink(feel.alpha(0xB0)));
            x -= p.px(35.0);
        }
        let big = Area::new(x - p.px(7.0), frame.y + p.px(14.0), p.px(38.0), p.px(38.0));
        let feel = p.key(big, TOGGLE);
        let (w, h) = (big.w * feel.scale(), big.h * feel.scale());
        p.canvas.fill(Area::new(big.x + (big.w - w) / 2.0, big.y + (big.h - h) / 2.0, w, h), w / 2.0, color);
        let ink = p.canvas.on(color);
        p.icon(if timer.running { '\u{E769}' } else { '\u{E768}' }, feel.icon(15.0), big, ink);
        let bar = Area::new(frame.x + p.px(PAD), frame.y + p.px(HEAD - 8.0), frame.w - p.px(2.0 * PAD), p.px(4.0));
        p.canvas.fill(bar, p.px(2.0), theme.ink(0x1C));
        p.canvas.fill_until(bar, p.px(2.0), color, bar.x + bar.w * (1.0 - timer.level));
    }

    fn paint_away(&self, p: &mut Painter, a: Area, away: Duration) {
        let theme = p.theme;
        p.canvas.fill(a, p.px(9.0), theme.ink(0x10));
        let line = Area::new(a.x + p.px(10.0), a.y + p.px(5.0), a.w - p.px(20.0), p.px(18.0));
        p.text((Face::Strong, 12.5), &format!("Kamu pergi {}", long_span(away.as_secs())), line, theme.ink(0xF4), DT_LEFT);
        let half = (a.w - p.px(26.0)) / 2.0;
        for (k, text, action) in [(0.0, "Tadi tetap kerja", COUNT), (1.0, "Tidak dihitung", DISMISS)] {
            let b = Area::new(a.x + p.px(10.0) + k * (half + p.px(6.0)), a.y + p.px(26.0), half, p.px(24.0));
            p.canvas.fill(b, p.px(6.0), theme.ink(0x14));
            p.button(text, b, theme.ink(0xF0), action);
        }
    }

    fn paint_tasks(&self, p: &mut Painter, frame: Area, top: f32) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), top, frame.w - p.px(2.0 * PAD), p.px(TITLE));
        p.text((Face::Strong, 12.0), "Fokus untuk tugas", column, theme.ink(0xC8), DT_LEFT);
        let tasks = self.tasks();
        if tasks.is_empty() {
            let row = Area { y: top + p.px(TITLE), h: p.px(ROW), ..column };
            p.text((Face::Text, 12.0), "Tulis tugasnya dulu di To-do", row, theme.ink(0x80), DT_LEFT);
        }
        for (k, (_, task)) in tasks.iter().enumerate() {
            let row = Area::new(frame.x + p.px(8.0), top + p.px(TITLE + ROW * k as f32), frame.w - p.px(16.0), p.px(ROW - 2.0));
            if p.hit(row, TASKS + k as u32) {
                p.canvas.fill(row, p.px(7.0), theme.ink(0x10));
            }
            let (accent, centre) = (p.accent(), (row.x + p.px(13.0), row.y + row.h / 2.0));
            p.canvas.ring(centre, p.px(6.0), p.px(1.4), 1.0, if task.active { accent } else { theme.ink(0x60) });
            if task.active {
                p.canvas.fill(Area::circle(centre.0, centre.1, p.px(3.2)), p.px(3.2), accent);
            }
            let time = task.focus_label().unwrap_or_default();
            let width = theme.measure(Face::Text, 11.0, &time) + p.px(2.0);
            let right = Area::new(row.x + row.w - width - p.px(8.0), row.y, width, row.h);
            p.text((Face::Text, 11.0), &time, right, theme.ink(0x98), DT_RIGHT);
            let left = centre.0 + p.px(14.0);
            let face = if task.active { Face::Strong } else { Face::Text };
            p.text((face, 12.5), task.text.trim(), Area { x: left, w: right.x - left - p.px(8.0), ..row }, theme.ink(0xE8), DT_LEFT);
        }
    }

    fn paint_days(&self, p: &mut Painter, frame: Area, top: f32, color: u32) {
        let theme = p.theme;
        let column = Area::new(frame.x + p.px(PAD), top, frame.w - p.px(2.0 * PAD), p.px(22.0));
        let total: u32 = self.days.iter().map(|d| d.1).sum();
        p.text((Face::Strong, 12.0), "7 hari terakhir", column, theme.ink(0xC8), DT_LEFT);
        p.text((Face::Text, 11.5), &span(u64::from(total) * 60), column, theme.ink(0x98), DT_RIGHT);
        let most = self.days.iter().map(|d| d.1).max().unwrap_or(0).max(25) as f32;
        let (step, tall) = (column.w / 7.0, p.px(30.0));
        for (k, (day, minutes)) in self.days.iter().enumerate() {
            let x = column.x + step * k as f32;
            let base = top + p.px(24.0) + tall;
            let height = (tall * *minutes as f32 / most).max(p.px(2.0));
            let here = *day == today();
            let bar = Area::new(x + p.px(5.0), base - height, step - p.px(10.0), height);
            p.canvas.fill(bar, p.px(3.0), if *minutes == 0 { theme.ink(0x22) } else { color & if here { 0xFFFF_FFFF } else { 0x90FF_FFFF } });
            let label = Area::new(x, base + p.px(2.0), step, p.px(15.0));
            let name: String = weekday(*day).chars().take(3).collect();
            p.text((if here { Face::Strong } else { Face::Text }, 10.5), &name, label, theme.ink(if here { 0xE0 } else { 0x88 }), DT_CENTER);
        }
    }
}

impl Panel for PomodoroPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let away = if self.away.is_some() { AWAY } else { 0.0 };
        let height = HEAD + away + TITLE + self.rows() * ROW + 8.0 + CHART + 10.0;
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let Some(timer) = self.timer.clone() else { return };
        self.paint_head(p, frame, &timer);
        let mut top = frame.y + p.px(HEAD);
        if let Some(away) = self.away {
            let a = Area::new(frame.x + p.px(8.0), top + p.px(2.0), frame.w - p.px(16.0), p.px(AWAY - 6.0));
            self.paint_away(p, a, away);
            top += p.px(AWAY);
        }
        self.paint_tasks(p, frame, top);
        let chart = top + p.px(TITLE + self.rows() * ROW + 8.0);
        self.paint_days(p, frame, chart, 0xFF00_0000 | timer.color);
        // Judul grafiknya membuka setelan, tempat grafik yang lebih lengkap.
        p.hit(Area::new(frame.x, chart, frame.w, p.px(CHART)), SETTINGS);
    }

    fn click(&mut self, action: u32) -> Response {
        match action {
            SETTINGS => Response::Settings(ID),
            action if action >= TASKS => {
                if let Some((index, _)) = self.tasks().get((action - TASKS) as usize) {
                    let index = *index;
                    self.book.focus_on(index);
                    if !cfg!(test) {
                        self.book.save();
                        self.stamp = Notebook::modified();
                    }
                }
                Response::Stay
            }
            action => Response::Press(self.module, action),
        }
    }

    fn refresh(&mut self, modules: &[Box<dyn Module>], cfg: &Config) -> bool {
        let Some(index) = modules.iter().position(|m| m.id() == ID) else { return false };
        let timer = modules[index].view(cfg, Detail::Full).into_iter().find_map(|e| match e {
            Element::Timer(timer) => Some(timer),
            _ => None,
        });
        let away = self.desk.lock().unwrap().away;
        let stale = !cfg!(test) && Notebook::modified() != self.stamp;
        if stale {
            self.load();
        }
        let changed = stale || timer != self.timer || away != self.away;
        (self.timer, self.away, self.module) = (timer, away, index);
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::tests::render;

    #[test]
    fn one_task_is_chosen_at_a_time() {
        let cfg = Config { modules: Vec::new(), ..Config::default() };
        let modules = crate::modules::all(&cfg);
        let Some(Element::Timer(timer)) = modules[modules.iter().position(|m| m.id() == ID).unwrap()].view(&cfg, Detail::Full).pop() else { panic!() };
        let mut panel = PomodoroPanel::example(timer);
        let actions: Vec<u32> = render(&mut panel, None).0.iter().map(|h| h.1).collect();
        for action in [TOGGLE, SKIP, RESET, COUNT, DISMISS, TASKS, TASKS + 2] {
            assert!(actions.contains(&action), "{action}");
        }
        assert!(matches!(panel.click(COUNT), Response::Press(_, COUNT)));
        panel.click(TASKS + 1);
        // Yang baru dipilih naik ke atas.
        assert_eq!(panel.tasks()[0].1.text, "Beli susu");
        assert_eq!(panel.book.tasks.iter().filter(|t| t.active).count(), 1);
    }
}
