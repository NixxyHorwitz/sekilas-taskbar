//! Rasa tombol: menyala halus saat ditunjuk mouse, mengecil saat ditekan, lalu memantul kembali.

use std::time::{Duration, Instant};

const GLOW: Duration = Duration::from_millis(110);
const SINK: Duration = Duration::from_millis(60);
const BOUNCE: Duration = Duration::from_millis(260);

/// Keadaan satu tombol pada satu saat.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Feel {
    /// 0.0 biasa, 1.0 sedang ditunjuk mouse.
    pub glow: f32,
    /// 1.0 tertekan penuh. Sedikit negatif saat memantul.
    pub press: f32,
}

impl Feel {
    pub const LIT: Self = Self { glow: 1.0, press: 0.0 };

    /// Ukuran tombol terhadap ukuran biasanya.
    pub fn scale(self) -> f32 {
        1.0 - 0.18 * self.press
    }

    /// Ukuran ikonnya, yang juga sedikit membesar saat ditunjuk.
    pub fn icon(self, size: f32) -> f32 {
        // Dibulatkan supaya jumlah ukuran huruf yang dibuat tetap sedikit.
        (size * (1.0 + 0.12 * self.glow) * self.scale() * 4.0).round() / 4.0
    }

    /// Kepekatan latar yang muncul di belakang ikonnya.
    pub fn back(self) -> u32 {
        (self.glow * (38.0 + 42.0 * self.press)).clamp(0.0, 255.0) as u32
    }

    /// Kepekatan yang berpindah dari `rest` ke penuh.
    pub fn alpha(self, rest: u32) -> u32 {
        rest + ((255 - rest) as f32 * self.glow) as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touched {
    pub action: u32,
    pub feel: Feel,
}

/// Tombol yang sedang atau baru saja disentuh, di satu modul atau satu pop-up.
#[derive(Default)]
pub struct Touch {
    action: Option<u32>,
    /// Terang sebelum dan sesudah perubahan terakhir.
    glow: (f32, f32),
    changed: Option<Instant>,
    pressed: Option<Instant>,
    released: Option<Instant>,
    /// Pengguna mematikan animasi Windows.
    still: bool,
}

/// Bagian `length` yang sudah berlalu sejak `start`.
fn share(start: Instant, length: Duration, now: Instant) -> f32 {
    (now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32()).min(1.0)
}

impl Touch {
    /// Mouse pindah ke tombol `action`, atau meninggalkan semuanya.
    pub fn point(&mut self, action: Option<u32>, lively: bool, now: Instant) {
        let target = if action.is_some() { 1.0 } else { 0.0 };
        if action.is_some() && action != self.action {
            *self = Self { action, glow: (0.0, 1.0), changed: Some(now), ..Self::default() };
        } else if self.action.is_some() && self.glow.1 != target {
            self.glow = (self.glow_at(now), target);
            self.changed = Some(now);
            self.release(now);
        }
        self.still = !lively;
    }

    pub fn press(&mut self, now: Instant) {
        if self.action.is_some() {
            (self.pressed, self.released) = (Some(now), None);
        }
    }

    /// `true` berarti tadi sedang ditekan.
    pub fn release(&mut self, now: Instant) -> bool {
        let held = self.pressed.is_some() && self.released.is_none();
        if held {
            self.released = Some(now);
        }
        held
    }

    fn glow_at(&self, now: Instant) -> f32 {
        let Some(changed) = self.changed.filter(|_| !self.still) else { return self.glow.1 };
        let left = 1.0 - share(changed, GLOW, now);
        self.glow.1 + (self.glow.0 - self.glow.1) * left * left
    }

    fn press_at(&self, now: Instant) -> f32 {
        let Some(pressed) = self.pressed else { return 0.0 };
        // Klik yang sangat cepat tetap terlihat tertekan sampai dasar.
        let released = self.released.map(|at| at.max(pressed + SINK));
        match released {
            _ if self.still => if self.released.is_none() { 1.0 } else { 0.0 },
            Some(released) if now >= released => {
                let time = share(released, BOUNCE, now);
                (1.0 - time) * (1.0 - time) * (5.0 * time).cos()
            }
            _ => {
                let left = 1.0 - share(pressed, SINK, now);
                1.0 - left * left
            }
        }
    }

    pub fn now(&self, now: Instant) -> Option<Touched> {
        let feel = Feel { glow: self.glow_at(now), press: self.press_at(now) };
        Some(Touched { action: self.action?, feel })
    }

    /// Masih ada gerakan yang perlu digambar.
    pub fn moving(&self, now: Instant) -> bool {
        let running = |start: Option<Instant>, length| start.is_some_and(|at| now < at + length);
        !self.still
            && (running(self.changed, GLOW)
                || running(self.pressed, SINK)
                || running(self.released.max(self.released.and(self.pressed.map(|p| p + SINK))), BOUNCE))
    }

    /// Melupakan tombol yang sudah padam.
    pub fn settle(&mut self, now: Instant) {
        if self.glow.1 == 0.0 && !self.moving(now) {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_click_sinks_fully_then_bounces_and_stops() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let feel = |touch: &Touch, ms| touch.now(at(ms)).unwrap().feel;
        let mut touch = Touch::default();
        assert!(touch.now(start).is_none() && !touch.moving(start));
        touch.point(Some(2), true, start);
        assert_eq!(feel(&touch, 0).glow, 0.0);
        assert!(feel(&touch, 50).glow > 0.5 && touch.moving(at(50)));
        assert_eq!(feel(&touch, 200), Feel::LIT);
        assert!(!touch.moving(at(200)));

        touch.press(at(200));
        assert!(touch.release(at(210)) && !touch.release(at(211)));
        assert_eq!(feel(&touch, 260).press, 1.0);
        assert!(feel(&touch, 390).press < 0.0, "harus memantul");
        assert!(touch.moving(at(500)) && !touch.moving(at(521)));
        assert_eq!(feel(&touch, 521), Feel::LIT);

        touch.point(None, true, at(600));
        assert!(feel(&touch, 650).glow < 1.0);
        touch.settle(at(650));
        assert!(touch.now(at(650)).is_some());
        touch.settle(at(711));
        assert!(touch.now(at(711)).is_none());
    }

    #[test]
    fn a_held_button_stays_down_without_redrawing() {
        let start = Instant::now();
        let later = start + Duration::from_secs(2);
        let mut touch = Touch::default();
        touch.point(Some(1), true, start);
        touch.press(start);
        assert_eq!(touch.now(later).unwrap().feel, Feel { glow: 1.0, press: 1.0 });
        assert!(!touch.moving(later));
        // Mouse yang pergi selagi menekan juga melepasnya.
        touch.point(None, true, later);
        assert!(!touch.release(later));
    }

    #[test]
    fn nothing_moves_when_windows_animations_are_off() {
        let now = Instant::now();
        let mut touch = Touch::default();
        touch.point(Some(1), false, now);
        assert_eq!(touch.now(now).unwrap().feel, Feel::LIT);
        touch.press(now);
        assert_eq!(touch.now(now).unwrap().feel.press, 1.0);
        touch.release(now);
        assert_eq!(touch.now(now).unwrap().feel.press, 0.0);
        assert!(!touch.moving(now));
        touch.point(None, false, now);
        touch.settle(now);
        assert!(touch.now(now).is_none());
    }
}
