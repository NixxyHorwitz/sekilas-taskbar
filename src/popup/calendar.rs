//! Kalender sebulan.

use super::{Key, Painter, Panel, Response};
use crate::canvas::Area;
use crate::render::{BRAND, Face, Theme};
use crate::store::{MONTHS, civil_from_days, days_from_civil, long_date, today};
use windows::Win32::Graphics::Gdi::{DT_CENTER, DT_LEFT};

const PAD: f32 = 14.0;
const CELL: f32 = 34.0;
const HEADER: f32 = 44.0;
const NAMES: f32 = 22.0;
const FOOTER: f32 = 34.0;
const LINES: i64 = 6;

const PREVIOUS: u32 = 1;
const NEXT: u32 = 2;
const TODAY: u32 = 3;
const DAY: u32 = 100;

pub struct CalendarPanel {
    /// Tahun dan bulan yang ditampilkan.
    month: (i64, i64),
    chosen: i64,
}

/// Hari Senin pertama yang tampil di lembar sebuah bulan.
fn first_cell((year, month): (i64, i64)) -> i64 {
    let first = days_from_civil(year, month, 1);
    // Hari ke-0 sejak epoch adalah Kamis, jadi Senin adalah sisa bagi 4.
    first - (first - 4).rem_euclid(7)
}

impl CalendarPanel {
    pub fn new(day: i64) -> Self {
        let (year, month, _) = civil_from_days(day);
        Self { month: (year, month), chosen: day }
    }

    fn turn(&mut self, by: i64) {
        let at = self.month.0 * 12 + self.month.1 - 1 + by;
        self.month = (at.div_euclid(12), at.rem_euclid(12) + 1);
    }

    fn note(&self) -> String {
        match self.chosen - today() {
            0 => format!("{} · hari ini", long_date(self.chosen)),
            days if days > 0 => format!("{} · {days} hari lagi", long_date(self.chosen)),
            days => format!("{} · {} hari lalu", long_date(self.chosen), -days),
        }
    }
}

impl Panel for CalendarPanel {
    fn size(&self, theme: &Theme) -> (f32, f32) {
        let height = HEADER + NAMES + CELL * LINES as f32 + FOOTER;
        (theme.px(2.0 * PAD + 7.0 * CELL).round(), theme.px(height).round())
    }

    fn paint(&mut self, p: &mut Painter, frame: Area) {
        let theme = p.theme;
        let left = frame.x + p.px(PAD);
        let row = Area::new(left + p.px(4.0), frame.y + p.px(10.0), p.px(7.0 * CELL), p.px(26.0));
        p.text((Face::Strong, 14.5), &format!("{} {}", MONTHS[self.month.1 as usize - 1], self.month.0), row, theme.ink(0xF4), DT_LEFT);
        let side = p.px(26.0);
        let right = left + p.px(7.0 * CELL) - side;
        p.icon_button('\u{E76C}', Area::new(right, row.y, side, side), NEXT);
        p.icon_button('\u{E76B}', Area::new(right - side, row.y, side, side), PREVIOUS);
        let accent = p.accent();
        p.button("Hari ini", Area::new(right - side - p.px(60.0), row.y, p.px(58.0), side), accent, TODAY);

        let cell = |p: &Painter, k: i64, top: f32, h: f32| Area::new(left + p.px(CELL * (k % 7) as f32), frame.y + p.px(top), p.px(CELL), p.px(h));
        for (name, k) in ["Sen", "Sel", "Rab", "Kam", "Jum", "Sab", "Min"].into_iter().zip(0..) {
            p.text((Face::Text, 11.0), name, cell(p, k, HEADER, NAMES), theme.ink(if k == 6 { 0xB0 } else { 0x80 }), DT_CENTER);
        }
        let (first, today) = (first_cell(self.month), today());
        for k in 0..7 * LINES {
            let day = first + k;
            let (_, month, date) = civil_from_days(day);
            let a = cell(p, k, HEADER + NAMES + CELL * (k / 7) as f32, CELL);
            let centre = (a.x + a.w / 2.0, a.y + a.h / 2.0);
            let radius = p.px(14.0);
            let hover = p.hit(a, DAY + k as u32);
            if day == today {
                p.canvas.fill(Area::circle(centre.0, centre.1, radius), radius, BRAND);
            } else if hover {
                p.canvas.fill(Area::circle(centre.0, centre.1, radius), radius, theme.ink(0x18));
            }
            if day == self.chosen && day != today {
                p.canvas.ring(centre, radius, p.px(1.5), 1.0, accent);
            }
            let ink = match (day == today, month == self.month.1, k % 7 == 6) {
                (true, ..) => p.canvas.on(BRAND),
                (_, false, _) => theme.ink(0x50),
                // Minggu selalu merah, seperti kalender dinding.
                (_, _, true) => if theme.is_light() { 0xFFC62F33 } else { 0xFFFF7A78 },
                _ => theme.ink(0xEC),
            };
            let face = if day == today { Face::Strong } else { Face::Text };
            p.text((face, 12.5), &date.to_string(), a, ink, DT_CENTER);
        }
        let note = Area::new(left, frame.y + frame.h - p.px(FOOTER - 4.0), p.px(7.0 * CELL), p.px(22.0));
        p.text((Face::Text, 11.5), &self.note(), note, theme.ink(0xA8), DT_CENTER);
    }

    fn click(&mut self, action: u32) -> Response {
        match action {
            PREVIOUS => self.turn(-1),
            NEXT => self.turn(1),
            TODAY => *self = Self::new(today()),
            day => {
                self.chosen = first_cell(self.month) + i64::from(day - DAY);
                let (year, month, _) = civil_from_days(self.chosen);
                self.month = (year, month);
            }
        }
        Response::Stay
    }

    fn key(&mut self, key: Key) {
        match key {
            Key::Left => self.turn(-1),
            Key::Right => self.turn(1),
            _ => *self = Self::new(today()),
        }
    }

    fn scroll(&mut self, pixels: f32) {
        self.turn(if pixels > 0.0 { 1 } else { -1 });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::render;
    use super::*;

    #[test]
    fn weeks_start_on_monday() {
        // 1 Januari 2027 adalah hari Jumat, jadi lembarnya mulai Senin 28 Desember.
        assert_eq!(first_cell((2027, 1)), days_from_civil(2026, 12, 28));
        assert_eq!(first_cell((2027, 2)), days_from_civil(2027, 2, 1));
    }

    #[test]
    fn months_turn_across_years_and_days_can_be_chosen() {
        let mut panel = CalendarPanel::new(days_from_civil(2027, 1, 15));
        panel.click(PREVIOUS);
        assert_eq!(panel.month, (2026, 12));
        panel.key(Key::Right);
        panel.key(Key::Right);
        assert_eq!(panel.month, (2027, 2));
        // Hari terakhir di lembar itu milik bulan berikutnya, jadi lembarnya ikut berganti.
        panel.click(DAY + 41);
        assert_eq!((panel.month, civil_from_days(panel.chosen)), ((2027, 3), (2027, 3, 14)));
        let (hits, size) = render(&mut panel, None);
        assert_eq!(hits.len(), 45);
        assert!(hits.iter().all(|(a, _)| a.x >= 0.0 && a.x + a.w <= size.0 && a.y + a.h <= size.1));
    }
}
