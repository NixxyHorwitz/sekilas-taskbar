//! Ringkasan Mode Kerja: hari ini, hari lain, dan seminggu.

use super::{Painter, Panel, Response};
use crate::canvas::Area;
use crate::config::Config;
use crate::desk::{long_span, span};
use crate::modules::details::size;
use crate::modules::work::{ALLOW, Held, Hold, ID, TOGGLE};
use crate::modules::{Module, glyph};
use crate::platform;
use crate::render::{Face, Theme};
use crate::store::{today, weekday};
use crate::work::recorder::Live;
use crate::work::report::{clock, short_date};
use crate::work::{AWAY, Session, day_report, journal, monday, week_report};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT, DT_RIGHT};

const WIDTH: f32 = 344.0;
const PAD: f32 = 14.0;
const APPS: usize = 5;
const TASKS: usize = 4;
const SESSIONS: usize = 4;
/// Tawaran izin dari penjaga fokus tampil selama ini.
const OFFER: Duration = Duration::from_secs(120);

const DAY: u32 = 10;
const WEEK: u32 = 11;
const BACK: u32 = 12;
const FORTH: u32 = 13;
const COPY: u32 = 14;
const SETTINGS: u32 = 15;
/// Membuka hari di kolom `aksi - BARS`.
const BARS: u32 = 100;
/// Menghapus sesi di baris `aksi - REMOVE`.
const REMOVE: u32 = 200;

/// Warna lima aplikasi teratas, lalu abu-abu untuk sisanya.
pub const COLORS: [u32; APPS] = [0xFF3F_A9F5, 0xFFFF_9F43, 0xFF2E_C4A0, 0xFFB0_8CFF, 0xFFF4_6A8B];

/// Hari pertama dan isi setiap harinya.
type Loaded = Arc<Mutex<Option<(i64, Vec<Vec<Session>>)>>>;

#[derive(Clone, Copy, PartialEq)]
enum Block {
    Head,
    Offer,
    Title,
    Tiles,
    Line,
    Bars,
    Apps,
    Tasks,
    Extra,
    Sessions,
    Empty,
    Foot,
}

pub struct WorkPanel {
    live: Live,
    held: Hold,
    module: usize,
    week: bool,
    /// Hari yang dilihat; untuk mingguan, hari Senin-nya yang dipakai.
    day: i64,
    loaded: Loaded,
    asked: i64,
    /// Tujuh hari, mulai hari Senin.
    days: Vec<Vec<Session>>,
    running: Option<Session>,
    offer: Option<Held>,
    /// Sesi yang tombol hapusnya baru ditekan sekali.
    sure: Option<i64>,
    copied: Option<Instant>,
    all: Session,
    /// Detik kerja di hari tercatat sebelumnya, dan harinya.
    before: Option<(i64, u32)>,
}

impl WorkPanel {
    pub fn new(live: Live, held: Hold) -> Self {
        let mut panel = Self {
            live, held, module: 0, week: false, day: today(), loaded: Loaded::default(), asked: i64::MIN, days: vec![Vec::new(); 7],
            running: None, offer: None, sure: None, copied: None, all: Session::default(), before: None,
        };
        panel.load();
        panel.sync();
        panel
    }

    #[cfg(test)]
    pub fn example(week: bool) -> Self {
        let mut panel = Self::new(Live::default(), Hold::default());
        let first = monday(panel.day);
        for (k, count) in [2, 1, 2, 0, 1, 1, 1].into_iter().enumerate() {
            panel.days[k] = (0..count).map(|n| Session::example((first + k as i64) * 1440 + 540 + 260 * n)).collect();
        }
        panel.week = week;
        panel.before = Some((panel.day - 1, 7000));
        panel.summarise();
        panel
    }

    /// Membaca minggu yang dilihat, ditambah minggu sebelumnya sebagai pembanding, di thread lain.
    fn load(&mut self) {
        let first = monday(self.day);
        self.asked = first;
        if cfg!(test) {
            return;
        }
        let loaded = self.loaded.clone();
        std::thread::spawn(move || {
            let days = (first - 7..first + 7).map(|day| journal::read(&journal::folder(), day)).collect();
            *loaded.lock().unwrap() = Some((first, days));
            platform::wake();
        });
    }

    /// Mengambil yang selesai dibaca dan keadaan rekaman sekarang. `true` berarti ada yang berubah.
    fn sync(&mut self) -> bool {
        let mut changed = false;
        let loaded = self.loaded.lock().unwrap().take();
        if let Some((_, mut days)) = loaded.filter(|l| l.0 == self.asked) {
            let sum = |day: &Vec<Session>| day.iter().map(|s| s.active).sum::<u32>();
            let here = (self.day - self.asked + 7) as usize;
            self.before = (0..here).rev().map(|k| (self.asked - 7 + k as i64, sum(&days[k]))).find(|d| d.1 > 0);
            if self.week {
                let total = days[..7].iter().map(sum).sum();
                self.before = Some((self.asked - 7, total)).filter(|b| b.1 > 0);
            }
            self.days = days.split_off(7);
            changed = true;
        }
        let running = self.live.lock().unwrap().clone();
        if running.is_none() && self.running.is_some() {
            self.load();
        }
        if running != self.running {
            self.running = running;
            changed = true;
        }
        let offer = self.held.lock().unwrap().clone().filter(|h| h.at.elapsed() < OFFER);
        if offer != self.offer {
            self.offer = offer;
            changed = true;
        }
        if self.copied.is_some_and(|at| at.elapsed() > Duration::from_secs(2)) {
            self.copied = None;
            changed = true;
        }
        if changed {
            self.summarise();
        }
        changed
    }

    /// Hari itu, termasuk sesi yang masih berjalan.
    fn sessions(&self, day: i64) -> Vec<Session> {
        let mut all = self.days.get((day - monday(self.day)) as usize).cloned().unwrap_or_default();
        if let Some(running) = self.running.as_ref().filter(|r| r.day() == day) {
            all.retain(|s| s.start != running.start);
            all.push(running.clone());
        }
        all
    }

    fn whole_week(&self) -> Vec<Vec<Session>> {
        let first = monday(self.day);
        (first..first + 7).map(|day| self.sessions(day)).collect()
    }

    fn summarise(&mut self) {
        self.all = if self.week { Session::sum(self.whole_week().iter().flatten()) } else { Session::sum(&self.sessions(self.day)) };
    }

    fn show_day(&mut self, day: i64, week: bool) {
        (self.day, self.week, self.sure) = (day.min(today()), week, None);
        self.load();
        self.summarise();
    }

    fn extras(&self) -> String {
        let mut parts = Vec::new();
        let commits: u32 = self.all.commits.values().sum();
        for (count, name) in [(commits, "commit"), (self.all.downloads.len() as u32, "unduhan"), (self.all.blocked, "gangguan ditahan")] {
            if count > 0 {
                parts.push(format!("{count} {name}"));
            }
        }
        if self.all.meeting >= 60 {
            parts.insert(0, format!("Mikrofon {}", span(self.all.meeting.into())));
        }
        parts.join(" · ")
    }

    fn blocks(&self) -> Vec<Block> {
        use Block::*;
        let mut blocks = vec![Head];
        if self.offer.is_some() {
            blocks.push(Offer);
        }
        blocks.push(Title);
        if self.week {
            blocks.push(Bars);
        }
        if self.all.active == 0 {
            blocks.extend([Empty, Foot]);
            return blocks;
        }
        blocks.push(Tiles);
        if !self.week {
            blocks.push(Line);
        }
        if !self.all.apps.is_empty() {
            blocks.push(Apps);
        }
        if !self.all.top_tasks(1).is_empty() {
            blocks.push(Tasks);
        }
        if !self.extras().is_empty() {
            blocks.push(Extra);
        }
        if !self.week {
            blocks.push(Sessions);
        }
        blocks.push(Foot);
        blocks
    }

    fn height(&self, block: Block) -> f32 {
        match block {
            Block::Head => 58.0,
            Block::Offer => 46.0,
            Block::Title => 46.0,
            Block::Tiles => 100.0,
            Block::Line => 44.0,
            Block::Bars => 96.0,
            Block::Apps => 24.0 + 24.0 * self.all.top_apps(APPS).len() as f32 + 6.0,
            Block::Tasks => 24.0 + 21.0 * self.all.top_tasks(TASKS).len() as f32 + 6.0,
            Block::Extra => 24.0,
            Block::Sessions => 24.0 + 22.0 * self.sessions(self.day).len().min(SESSIONS) as f32,
            Block::Empty => 58.0,
            Block::Foot => 40.0,
        }
    }

    fn color(&self, name: &str) -> Option<u32> {
        // Urutan pertama kali dibuka tidak berubah selama sehari, jadi warnanya juga tidak.
        let top = self.all.top_apps(APPS);
        let known = self.all.apps.iter().filter(|a| top.iter().any(|t| t.name == a.name));
        known.zip(COLORS).find(|(app, _)| app.name == name).map(|(_, color)| color)
    }

    fn paint_block(&self, p: &mut Painter, block: Block, a: Area) {
        let theme = p.theme;
        let column = Area::new(a.x + p.px(PAD), a.y, a.w - p.px(2.0 * PAD), a.h);
        let heading = |p: &mut Painter, left: &str, right: &str| {
            let row = Area { h: p.px(24.0), ..column };
            p.text((Face::Strong, 12.0), left, row, p.theme.ink(0xC8), DT_LEFT);
            p.text((Face::Text, 11.0), right, row, p.theme.ink(0x88), DT_RIGHT);
        };
        match block {
            Block::Head => {
                let badge = Area::new(column.x, a.y + p.px(12.0), p.px(34.0), p.px(34.0));
                let color = if self.running.is_some() { 0xFF1F_9D72 } else { 0xFF5B_6472 };
                p.canvas.fill(badge, p.px(9.0), color);
                let ink = p.canvas.on(color);
                p.icon(glyph(ID), 16.0, badge, ink);
                let line = Area::new(badge.x + p.px(44.0), a.y + p.px(11.0), p.px(150.0), p.px(19.0));
                let (title, text) = match &self.running {
                    Some(s) => (format!("Bekerja {}", span(s.active.into())), format!("Sejak {}", clock(s.start))),
                    None => ("Mode Kerja".into(), "Tidak sedang merekam".into()),
                };
                p.text((Face::Strong, 14.0), &title, line, theme.ink(0xFF), DT_LEFT);
                p.text((Face::Text, 11.5), &text, Area { y: line.y + p.px(18.0), h: p.px(16.0), ..line }, theme.ink(0x98), DT_LEFT);
                let button = Area::new(column.x + column.w - p.px(78.0), a.y + p.px(14.0), p.px(78.0), p.px(30.0));
                let (text, back) = if self.running.is_some() { ("Selesai", theme.ink(0x1C)) } else { ("Mulai", 0xFF1F_9D72) };
                let hover = p.hit(button, TOGGLE);
                p.canvas.fill(button, p.px(8.0), back);
                if hover {
                    p.canvas.fill(button, p.px(8.0), 0x20FF_FFFF);
                }
                let ink = if self.running.is_some() { theme.ink(0xF4) } else { p.canvas.on(back) };
                p.text((Face::Strong, 12.5), text, button, ink, DT_CENTER);
            }
            Block::Offer => {
                let Some(held) = &self.offer else { return };
                let card = Area::new(a.x + p.px(8.0), a.y, a.w - p.px(16.0), p.px(38.0));
                p.canvas.fill(card, p.px(9.0), 0x2ED9_7A1E);
                let text = if held.allowed { format!("{} diizinkan 5 menit", held.app) } else { format!("{} diminimalkan", held.app) };
                p.text((Face::Strong, 12.0), &text, Area { x: card.x + p.px(10.0), w: card.w - p.px(120.0), ..card }, theme.ink(0xF0), DT_LEFT);
                if !held.allowed {
                    let button = Area::new(card.x + card.w - p.px(108.0), card.y + p.px(7.0), p.px(100.0), p.px(24.0));
                    p.canvas.fill(button, p.px(6.0), theme.ink(0x18));
                    p.button("Izinkan 5 menit", button, theme.ink(0xF4), ALLOW);
                }
            }
            Block::Title => {
                let mut x = column.x - p.px(4.0);
                for (text, action, on) in [("Hari", DAY, !self.week), ("Minggu", WEEK, self.week)] {
                    let face = if on { Face::Strong } else { Face::Text };
                    let tab = Area::new(x, a.y + p.px(2.0), theme.measure(face, 12.0, text) + p.px(18.0), p.px(24.0));
                    let hover = p.hit(tab, action);
                    if on || hover {
                        p.canvas.fill(tab, p.px(7.0), theme.ink(if on { 0x18 } else { 0x0C }));
                    }
                    p.text((face, 12.0), text, tab, theme.ink(if on { 0xFF } else { 0x9C }), DT_CENTER);
                    x += tab.w + p.px(3.0);
                }
                let side = p.px(24.0);
                let right = column.x + column.w + p.px(4.0);
                let more = if self.week { monday(self.day) + 7 <= today() } else { self.day < today() };
                if more {
                    p.icon_button('\u{E76C}', Area::new(right - side, a.y + p.px(2.0), side, side), FORTH);
                }
                let first = monday(self.day);
                let text = match (self.week, today() - self.day) {
                    (true, _) => format!("{} – {}", short_date(first), short_date(first + 6)),
                    (_, 0) => "Hari ini".into(),
                    (_, 1) => "Kemarin".into(),
                    _ => format!("{}, {}", weekday(self.day), short_date(self.day)),
                };
                let width = theme.measure(Face::Text, 12.0, &text) + p.px(8.0);
                let label = Area::new(right - side - width, a.y + p.px(2.0), width, side);
                p.text((Face::Text, 12.0), &text, label, theme.ink(0xD0), DT_CENTER);
                p.icon_button('\u{E76B}', Area::new(label.x - side, a.y + p.px(2.0), side, side), BACK);
                // Dibanding hari atau minggu sebelumnya.
                if let (Some((day, seconds)), true) = (self.before, self.all.active > 0) {
                    let (more, gap) = (self.all.active >= seconds, self.all.active.abs_diff(seconds));
                    let than = if self.week { "minggu lalu".into() } else { weekday(day).to_string() };
                    let text = if gap < 60 { format!("Sama dengan {than}") } else { format!("{} {} dari {than}", long_span(gap.into()), if more { "lebih lama" } else { "lebih singkat" }) };
                    p.text((Face::Text, 11.0), &text, Area { y: a.y + p.px(27.0), h: p.px(16.0), ..column }, theme.ink(0x88), DT_LEFT);
                }
            }
            Block::Tiles => {
                let tiles = [
                    ("Bekerja", span(self.all.active.into())),
                    ("Fokus", if self.all.rounds > 0 { format!("{} · {}×", span(self.all.focus.into()), self.all.rounds) } else { span(self.all.focus.into()) }),
                    ("Tanpa jeda", span(self.all.stretch.into())),
                    ("Turun", size(self.all.down)),
                    ("Naik", size(self.all.up)),
                    ("Pindah app", format!("{}×", self.all.switches)),
                ];
                let (gap, tall) = (p.px(6.0), p.px(42.0));
                let wide = (a.w - p.px(16.0) - 2.0 * gap) / 3.0;
                for (k, (name, value)) in tiles.iter().enumerate() {
                    let tile = Area::new(a.x + p.px(8.0) + (k % 3) as f32 * (wide + gap), a.y + (k / 3) as f32 * (tall + gap), wide, tall);
                    p.canvas.fill(tile, p.px(8.0), theme.ink(0x0D));
                    let line = Area::new(tile.x + p.px(9.0), tile.y + p.px(4.0), tile.w - p.px(12.0), p.px(15.0));
                    p.text((Face::Text, 10.5), name, line, theme.ink(0x90), DT_LEFT);
                    p.text((Face::Strong, 13.0), value, Area { y: line.y + p.px(15.0), h: p.px(19.0), ..line }, theme.ink(0xFF), DT_LEFT);
                }
            }
            Block::Line => {
                let total: u32 = self.all.line.iter().map(|l| l.1).sum();
                let bar = Area::new(column.x, a.y + p.px(4.0), column.w, p.px(14.0));
                p.canvas.fill(bar, p.px(4.0), theme.ink(0x12));
                let mut x = bar.x;
                for (name, minutes) in &self.all.line {
                    let wide = bar.w * *minutes as f32 / total.max(1) as f32;
                    if name != AWAY {
                        let color = self.color(name).unwrap_or(theme.ink(0x50));
                        p.canvas.fill(Area { x, w: (wide - 0.6).max(0.6), ..bar }, p.px(1.5), color);
                    }
                    x += wide;
                }
                let below = Area { y: a.y + p.px(20.0), h: p.px(16.0), ..column };
                p.text((Face::Text, 10.5), &clock(self.all.start), below, theme.ink(0x80), DT_LEFT);
                p.text((Face::Text, 10.5), &format!("Diam {}", span(self.all.away.into())), below, theme.ink(0x80), DT_CENTER);
                p.text((Face::Text, 10.5), &clock(self.all.end), below, theme.ink(0x80), DT_RIGHT);
            }
            Block::Bars => {
                let days: Vec<u32> = self.whole_week().iter().map(|d| d.iter().map(|s| s.active).sum()).collect();
                let most = days.iter().copied().max().unwrap_or(0).max(3600) as f32;
                let (step, tall, first) = (column.w / 7.0, p.px(50.0), monday(self.day));
                for (k, seconds) in days.iter().enumerate() {
                    let x = column.x + step * k as f32;
                    let base = a.y + p.px(16.0) + tall;
                    let whole = Area::new(x, a.y, step, a.h - p.px(8.0));
                    if p.hit(whole, BARS + k as u32) {
                        p.canvas.fill(whole, p.px(7.0), theme.ink(0x0E));
                    }
                    let height = (tall * *seconds as f32 / most).max(p.px(2.0));
                    let bar = Area::new(x + p.px(9.0), base - height, step - p.px(18.0), height);
                    p.canvas.fill(bar, p.px(3.0), if *seconds > 0 { 0xFF1F_9D72 } else { theme.ink(0x22) });
                    if *seconds >= 60 {
                        let hours = format!("{},{}", seconds / 3600, seconds % 3600 / 360);
                        p.text((Face::Text, 10.0), &hours, Area::new(x, base - height - p.px(14.0), step, p.px(13.0)), theme.ink(0xA8), DT_CENTER);
                    }
                    let name: String = weekday(first + k as i64).chars().take(3).collect();
                    let here = first + k as i64 == today();
                    p.text((if here { Face::Strong } else { Face::Text }, 10.5), &name, Area::new(x, base + p.px(2.0), step, p.px(15.0)), theme.ink(if here { 0xE0 } else { 0x88 }), DT_CENTER);
                }
            }
            Block::Apps => {
                heading(p, "Paling sering dipakai", "");
                let top = self.all.top_apps(APPS);
                let most = top.first().map_or(1, |t| t.seconds.max(1)) as f32;
                for (k, app) in top.iter().enumerate() {
                    let row = Area::new(column.x, a.y + p.px(24.0 + 24.0 * k as f32), column.w, p.px(18.0));
                    p.text((Face::Text, 12.0), &app.name, Area { w: p.px(96.0), ..row }, theme.ink(0xE8), DT_LEFT);
                    let bar = Area::new(row.x + p.px(100.0), row.y + p.px(5.0), row.w - p.px(208.0), p.px(8.0));
                    let color = self.color(&app.name).unwrap_or(theme.ink(0x50));
                    p.canvas.fill(Area { w: (bar.w * app.seconds as f32 / most).max(p.px(3.0)), ..bar }, p.px(3.0), color);
                    p.text((Face::Strong, 11.5), &span(app.seconds.into()), Area { w: row.w - p.px(40.0), ..row }, theme.ink(0xF0), DT_RIGHT);
                    p.text((Face::Text, 11.0), &format!("{}×", app.opened), row, theme.ink(0x88), DT_RIGHT);
                }
            }
            Block::Tasks => {
                heading(p, "Tugas", "");
                for (k, (name, seconds, done)) in self.all.top_tasks(TASKS).into_iter().enumerate() {
                    let row = Area::new(column.x, a.y + p.px(24.0 + 21.0 * k as f32), column.w, p.px(19.0));
                    let ink = if done { 0xFF1F_9D72 } else { theme.ink(0x70) };
                    p.icon(if done { '\u{E73E}' } else { '\u{E916}' }, 10.0, Area { w: p.px(12.0), ..row }, ink);
                    p.text((Face::Text, 12.0), name, Area { x: row.x + p.px(20.0), w: row.w - p.px(92.0), ..row }, theme.ink(0xE8), DT_LEFT);
                    let time = if seconds >= 60 { span(seconds.into()) } else { "Selesai".into() };
                    p.text((Face::Strong, 11.5), &time, row, theme.ink(0xF0), DT_RIGHT);
                }
            }
            Block::Extra => p.text((Face::Text, 11.5), &self.extras(), Area { h: p.px(18.0), ..column }, theme.ink(0xA8), DT_LEFT),
            Block::Sessions => {
                heading(p, "Sesi", "");
                let all = self.sessions(self.day);
                for (k, session) in all.iter().rev().take(SESSIONS).enumerate() {
                    let row = Area::new(column.x, a.y + p.px(24.0 + 22.0 * k as f32), column.w, p.px(20.0));
                    let running = self.running.as_ref().is_some_and(|r| r.start == session.start);
                    let end = if running { "sekarang".into() } else { clock(session.end) };
                    p.text((Face::Text, 12.0), &format!("{} – {end}", clock(session.start)), row, theme.ink(0xD8), DT_LEFT);
                    p.text((Face::Strong, 11.5), &span(session.active.into()), Area { w: row.w - p.px(56.0), ..row }, theme.ink(0xF0), DT_RIGHT);
                    if !running {
                        let sure = self.sure == Some(session.start);
                        let button = Area::new(row.x + row.w - p.px(48.0), row.y, p.px(52.0), row.h);
                        p.button(if sure { "Yakin?" } else { "Hapus" }, button, if sure { 0xFFE0_443A } else { theme.ink(0x80) }, REMOVE + k as u32);
                    }
                }
            }
            Block::Empty => {
                let line = Area { y: a.y + p.px(10.0), h: p.px(18.0), ..column };
                p.text((Face::Strong, 12.5), "Belum ada yang dicatat", line, theme.ink(0xC8), DT_CENTER);
                let hint = if self.day == today() { "Tekan Mulai, atau jalankan Pomodoro" } else { "Pilih hari lain" };
                p.text((Face::Text, 11.5), hint, Area { y: line.y + p.px(18.0), ..line }, theme.ink(0x88), DT_CENTER);
            }
            Block::Foot => {
                let row = Area::new(a.x + p.px(8.0), a.y + p.px(8.0), a.w - p.px(16.0), p.px(24.0));
                let accent = p.accent();
                let name = if self.week { "Salin laporan mingguan" } else { "Salin ringkasan" };
                let text = if self.copied.is_some() { "Tersalin" } else { name };
                let width = theme.measure(Face::Text, 11.5, name) + p.px(14.0);
                p.button(text, Area { w: width, ..row }, accent, COPY);
                let width = p.px(64.0);
                p.button("Setelan", Area { x: row.x + row.w - width, w: width, ..row }, theme.ink(0xA0), SETTINGS);
            }
        }
    }
}

impl Panel for WorkPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height: f32 = self.blocks().into_iter().map(|b| self.height(b)).sum();
        (theme.px(WIDTH).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let mut y = frame.y;
        for block in self.blocks() {
            let h = p.px(self.height(block));
            self.paint_block(p, block, Area { y, h, ..frame });
            y += h;
        }
    }

    fn click(&mut self, action: u32) -> Response {
        let sure = self.sure.take();
        let step = if self.week { 7 } else { 1 };
        match action {
            TOGGLE | ALLOW => return Response::Press(self.module, action),
            DAY => self.show_day(self.day, false),
            WEEK => self.show_day(self.day, true),
            BACK => self.show_day(self.day - step, self.week),
            FORTH => self.show_day(self.day + step, self.week),
            COPY => {
                let text = if self.week { week_report(monday(self.day), &self.whole_week()) } else { day_report(self.day, &self.sessions(self.day)) };
                if !cfg!(test) {
                    platform::set_clipboard(&text);
                }
                self.copied = Some(Instant::now());
            }
            SETTINGS => return Response::Settings(ID),
            action if (BARS..BARS + 7).contains(&action) => self.show_day(monday(self.day) + i64::from(action - BARS), false),
            action if action >= REMOVE => {
                let all = self.sessions(self.day);
                let Some(start) = all.iter().rev().nth((action - REMOVE) as usize).map(|s| s.start) else { return Response::Stay };
                if sure != Some(start) {
                    self.sure = Some(start);
                    return Response::Stay;
                }
                let at = (self.day - monday(self.day)) as usize;
                self.days[at].retain(|s| s.start != start);
                self.summarise();
                if !cfg!(test) {
                    std::thread::spawn(move || journal::remove(&journal::folder(), start));
                }
            }
            _ => {}
        }
        Response::Stay
    }

    fn refresh(&mut self, modules: &[Box<dyn Module>], _cfg: &Config) -> bool {
        self.module = modules.iter().position(|m| m.id() == ID).unwrap_or(self.module);
        self.sync()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::tests::render;
    use crate::store::long_date;

    #[test]
    fn a_session_is_removed_after_asking() {
        let mut panel = WorkPanel::example(false);
        panel.day = monday(panel.day);
        panel.summarise();
        let whole = panel.all.active;
        panel.click(REMOVE);
        assert_eq!(panel.all.active, whole);
        panel.click(COPY);
        panel.click(REMOVE);
        // Tombol lain di antaranya membatalkan pertanyaannya.
        assert_eq!(panel.all.active, whole);
        panel.click(REMOVE);
        assert_eq!(panel.all.active, whole / 2);
    }

    #[test]
    fn days_and_weeks_can_be_walked() {
        let mut panel = WorkPanel::example(true);
        let (hits, (_, tall)) = render(&mut panel, None);
        assert!(hits.iter().any(|h| h.1 == BARS + 6) && hits.iter().all(|(a, _)| a.y + a.h <= tall));
        assert_eq!(panel.all.active, 8 * Session::example(0).active);
        panel.click(BARS);
        assert!(!panel.week && panel.day == monday(today()));
        panel.click(BACK);
        assert_eq!(panel.day, monday(today()) - 1);
        // Tidak bisa melewati hari ini.
        panel.click(WEEK);
        (0..3).for_each(|_| drop(panel.click(FORTH)));
        assert_eq!(panel.day, today());
        assert!(!long_date(panel.day).is_empty());
    }
}
