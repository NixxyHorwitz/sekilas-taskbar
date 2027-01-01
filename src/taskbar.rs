//! Letak taskbar dan ruang kosongnya.
//!
//! Taskbar Windows 11 digambar dengan XAML. Window lamanya masih ada, tapi ukurannya
//! tidak sama dengan tombol yang terlihat, jadi posisi tombol dibaca lewat UI Automation.
//! Panggilan itu cukup mahal, sehingga hanya dilakukan (di thread sendiri) setelah window
//! lama tadi berubah, yang murah untuk dipantau.

use crate::layout::Space;
use crate::platform;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, GetWindowRect};
use windows::core::{PCWSTR, Result, w};

const WATCH_MS: u64 = 400;
/// Saat taskbar tidak terlihat.
const UNSEEN_MS: u64 = 1500;
/// Pembacaan penuh tetap diulang sesekali, untuk perubahan yang tidak menggerakkan window lama.
const FULL_READ_EVERY: u32 = 20;

/// Tombol di luar area tray, dalam koordinat layar. Kosong selama belum terbaca.
static BUTTONS: Mutex<Vec<Button>> = Mutex::new(Vec::new());

#[derive(Clone, Debug, PartialEq)]
struct Button {
    left: i32,
    right: i32,
    /// Cuaca bawaan Windows. Letaknya di ujung kiri, atau dekat tray saat ikon rata kiri.
    weather: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Taskbar {
    pub hwnd: HWND,
    pub height: i32,
    pub dpi: u32,
    /// Relatif terhadap tepi kiri taskbar.
    pub space: Space,
}

impl Taskbar {
    pub fn find() -> Option<Self> {
        unsafe {
            let hwnd = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
            let bar = rect(hwnd)?;
            let tray = child_rect(hwnd, w!("TrayNotifyWnd"))?;
            let space = free_space(&BUTTONS.lock().unwrap(), bar.left, tray.left);
            Some(Self {
                hwnd,
                height: bar.bottom - bar.top,
                dpi: GetDpiForWindow(hwnd).max(96),
                space: space?,
            })
        }
    }
}

fn rect(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    Some(r)
}

fn child_rect(parent: HWND, class: PCWSTR) -> Option<RECT> {
    rect(unsafe { FindWindowExW(parent, None, class, None) }.ok()?)
}

fn free_space(buttons: &[Button], bar_left: i32, tray_left: i32) -> Option<Space> {
    let apps = || buttons.iter().filter(|b| !b.weather);
    let first = apps().map(|b| b.left).min()?;
    let last = apps().map(|b| b.right).max()?;
    let mut space = Space { left: (0, first - bar_left), right: (last - bar_left, tray_left - bar_left) };
    for weather in buttons.iter().filter(|b| b.weather) {
        if weather.right <= first {
            space.left.0 = weather.right - bar_left;
        } else if weather.left >= last {
            space.right.1 = space.right.1.min(weather.left - bar_left);
        }
    }
    // Beri jarak kecil dari tombol di kedua sisi.
    let inset = |(from, to): (i32, i32)| (from + 4, (to - 4).max(from + 4));
    Some(Space { left: inset(space.left), right: inset(space.right) })
}

pub fn watch_buttons() {
    std::thread::spawn(|| unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(automation) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        let (mut previous, mut pending, mut idle) = (None, 0, 0);
        loop {
            let current = fingerprint();
            if current != previous {
                previous = current;
                // Dibaca beberapa kali, karena tombolnya bergeser dengan animasi.
                pending = 3;
            }
            idle += 1;
            if pending > 0 || idle >= FULL_READ_EVERY {
                pending = (pending - 1).max(0);
                idle = 0;
                // Saat gagal (misalnya Explorer sedang dimulai ulang), posisi terakhir tetap dipakai.
                if let Ok(buttons) = read_buttons(&automation) {
                    let changed = {
                        let mut known = BUTTONS.lock().unwrap();
                        let changed = *known != buttons;
                        *known = buttons;
                        changed
                    };
                    if changed {
                        platform::wake();
                    }
                }
            }
            let pause = if platform::unseen() { UNSEEN_MS } else { WATCH_MS };
            std::thread::sleep(Duration::from_millis(pause));
        }
    });
}

unsafe fn fingerprint() -> Option<[Option<RECT>; 4]> {
    let bar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
    let child = |class| child_rect(bar, class);
    Some([rect(bar), child(w!("ReBarWindow32")), child(w!("TrayNotifyWnd")), child(w!("Start"))])
}

unsafe fn read_buttons(automation: &IUIAutomation) -> Result<Vec<Button>> {
    unsafe {
        let bar = FindWindowW(w!("Shell_TrayWnd"), None)?;
        // Mulai dari lapisan XAML, supaya widget kita sendiri tidak ikut ditelusuri.
        let xaml = FindWindowExW(bar, None, w!("Windows.UI.Composition.DesktopWindowContentBridge"), None)?;
        let cache = automation.CreateCacheRequest()?;
        for property in [
            UIA_ControlTypePropertyId,
            UIA_ClassNamePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_BoundingRectanglePropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        let found = automation.ElementFromHandle(xaml)?.FindAllBuildCache(
            TreeScope_Descendants,
            &automation.CreateTrueCondition()?,
            &cache,
        )?;
        let mut buttons = Vec::new();
        for index in 0..found.Length()? {
            let element = found.GetElement(index)?;
            if element.CachedControlType()? != UIA_ButtonControlTypeId
                || element.CachedClassName()?.to_string().starts_with("SystemTray.")
            {
                continue;
            }
            let r = element.CachedBoundingRectangle()?;
            if r.right > r.left {
                let weather = element.CachedAutomationId()?.to_string() == "WidgetsButton";
                buttons.push(Button { left: r.left, right: r.right, weather });
            }
        }
        Ok(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(left: i32, right: i32, weather: bool) -> Button {
        Button { left, right, weather }
    }

    #[test]
    fn centred_icons_leave_space_on_both_sides() {
        let apps = [button(696, 741, false), button(1181, 1225, false)];
        let space = free_space(&apps, 0, 1706).unwrap();
        assert_eq!(space, Space { left: (4, 692), right: (1229, 1702) });

        let mut with_weather = apps.to_vec();
        with_weather.push(button(6, 158, true));
        assert_eq!(free_space(&with_weather, 0, 1706).unwrap().left, (162, 692));
    }

    #[test]
    fn left_aligned_icons_keep_the_weather_button_clear() {
        let buttons = [button(0, 45, false), button(45, 90, false), button(1550, 1700, true)];
        let space = free_space(&buttons, 0, 1706).unwrap();
        assert_eq!(space.right, (94, 1546));
        assert_eq!(space.left.0, space.left.1);
    }

    #[test]
    fn unknown_until_first_read() {
        assert_eq!(free_space(&[], 0, 1706), None);
    }
}
