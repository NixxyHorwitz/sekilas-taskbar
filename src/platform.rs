//! Pembungkus kecil untuk API Windows: tema, autostart, ikon tray, notifikasi.

use crate::config::Config;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("Sekilas");
const TRAY_ID: u32 = 1;

/// Teks dari penampung berukuran tetap. Isinya berakhir di nol pertama: Windows kadang
/// meninggalkan sisa memori di belakangnya.
pub fn fixed_text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Pengguna tidak mematikan efek animasi di setelan Windows.
pub fn animations() -> bool {
    let mut on = BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default()) };
    on.as_bool()
}

/// Pesan yang dikirim ikon tray ke window utama.
pub const WM_TRAY: u32 = WM_APP + 1;
/// Dikirim thread latar saat ada data baru untuk ditampilkan.
pub const WM_WAKE: u32 = WM_APP + 2;
/// Dikirim saat Sekilas dibuka lagi padahal sudah berjalan.
pub const WM_OPENED_AGAIN: u32 = WM_APP + 3;
/// Dikirim jendela pengaturan setelah menyimpan, supaya perubahannya langsung terlihat.
pub const WM_RELOAD: u32 = WM_APP + 4;

static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static UNSEEN: AtomicBool = AtomicBool::new(false);
/// Pengganti `WM_WAKE` di jendela pengaturan, yang memakai modul yang sama untuk pratinjau.
static WAKE_HOOK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub fn set_wake_hook(hook: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE_HOOK.set(Box::new(hook));
}

pub fn set_main_window(hwnd: HWND) {
    MAIN_WINDOW.store(hwnd.0 as isize, Relaxed);
}

/// Meminta thread UI menyegarkan tampilan. Aman dipanggil dari thread mana pun.
pub fn wake() {
    if let Some(hook) = WAKE_HOOK.get() {
        hook();
    }
    let main = HWND(MAIN_WINDOW.load(Relaxed) as *mut _);
    if !main.is_invalid() {
        let _ = unsafe { PostMessageW(main, WM_WAKE, WPARAM(0), LPARAM(0)) };
    }
}

pub fn taskbar_is_light() -> bool {
    let (mut value, mut size) = (0u32, 4u32);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("SystemUsesLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        ) == ERROR_SUCCESS
            && value != 0
    }
}

pub fn autostart_enabled() -> bool {
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS
    }
}

/// Memeriksa apakah widget sedang tidak terlihat: ada aplikasi layar penuh, atau laptop terkunci.
pub fn look_for_cover() -> bool {
    let state = unsafe { SHQueryUserNotificationState() };
    let covered = state.is_ok_and(|s| matches!(s, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE | QUNS_NOT_PRESENT));
    UNSEEN.store(covered, Relaxed);
    covered
}

/// Hasil pemeriksaan terakhir, untuk thread latar yang bisa ikut melambat.
pub fn unseen() -> bool {
    UNSEEN.load(Relaxed)
}

/// Menjalankan `exe` tiap kali pengguna masuk, atau berhenti melakukannya.
pub fn set_autostart(exe: Option<&Path>) {
    unsafe {
        if let Some(exe) = exe {
            let command = HSTRING::from(format!("\"{}\" --widget", exe.display()));
            let bytes = (command.len() as u32 + 1) * 2;
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                bytes,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE);
        }
    }
}

/// Membuka program di thread terpisah, supaya taskbar tidak ikut menunggu.
pub fn open(program: &str, arguments: &str) {
    let (program, arguments) = (HSTRING::from(program), HSTRING::from(arguments));
    std::thread::spawn(move || unsafe {
        ShellExecuteW(None, w!("open"), &program, &arguments, None, SW_SHOWNORMAL);
    });
}

/// Membuka jendela pengaturan, langsung di halaman modul tertentu kalau `page` diisi.
pub fn open_settings(page: &str) {
    if let Ok(exe) = std::env::current_exe() {
        open(&exe.display().to_string(), &if page.is_empty() { String::new() } else { format!("--page {page}") });
    }
}

pub fn clipboard() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT.0.into()).ok().and_then(|handle| {
            let memory = HGLOBAL(handle.0);
            let start = GlobalLock(memory).cast::<u16>();
            let text = (!start.is_null()).then(|| PCWSTR(start).to_string().ok()).flatten();
            let _ = GlobalUnlock(memory);
            text
        });
        let _ = CloseClipboard();
        text
    }
}

pub fn set_clipboard(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2) {
            let target = GlobalLock(memory).cast::<u16>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
                let _ = GlobalUnlock(memory);
                // Setelah berhasil, memorinya menjadi milik Windows.
                let _ = SetClipboardData(CF_UNICODETEXT.0.into(), HANDLE(memory.0));
            }
        }
        let _ = CloseClipboard();
    }
}

pub fn edit_config() {
    open("notepad.exe", &format!("\"{}\"", Config::path().display()));
}

fn tray_data(owner: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: owner,
        uID: TRAY_ID,
        ..Default::default()
    }
}

fn copy_text(target: &mut [u16], text: &str) {
    let room = target.len() - 1;
    for (slot, unit) in target[..room].iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
    }
}

/// Ikon cadangan di tray, supaya menu tetap bisa dibuka saat semua modul dimatikan.
pub fn add_tray_icon(owner: HWND) {
    let mut data = tray_data(owner);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    copy_text(&mut data.szTip, "Sekilas");
    static ICON: OnceLock<usize> = OnceLock::new();
    data.hIcon = app_icon(&ICON, SM_CXSMICON);
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
}

/// Ikon nomor 1 yang ditanam oleh build.rs. Dimuat sekali dan tidak pernah dibuang: Windows masih
/// membacanya setelah `Shell_NotifyIconW` selesai, dan notifikasinya batal tampil kalau ikonnya
/// sudah tidak ada.
fn app_icon(kept: &OnceLock<usize>, metric: SYSTEM_METRICS_INDEX) -> HICON {
    let icon = kept.get_or_init(|| unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let size = GetSystemMetrics(metric);
        let icon = LoadImageW(module, PCWSTR(1 as *const u16), IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
        icon.unwrap_or_default().0 as usize
    });
    HICON(*icon as _)
}

pub fn remove_tray_icon(owner: HWND) {
    let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &tray_data(owner)) };
}

pub fn notify(owner: HWND, title: &str, body: &str, silent: bool) {
    let mut data = tray_data(owner);
    data.uFlags = NIF_INFO;
    static ICON: OnceLock<usize> = OnceLock::new();
    data.hBalloonIcon = app_icon(&ICON, SM_CXICON);
    data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
    if silent {
        data.dwInfoFlags |= NIIF_NOSOUND;
    }
    copy_text(&mut data.szInfoTitle, title);
    copy_text(&mut data.szInfo, body);
    let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}
