//! Pembungkus kecil untuk API Windows: tema, autostart, ikon tray, notifikasi.

use crate::config::{Config, SaverConfig};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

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

static LEAN: AtomicBool = AtomicBool::new(false);
static STILL: AtomicBool = AtomicBool::new(false);

/// Memeriksa apakah laptop perlu dihemat: memakai baterai, atau penghemat Windows menyala.
pub fn look_for_power(cfg: &SaverConfig) {
    let mut status = SYSTEM_POWER_STATUS::default();
    let known = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();
    let saving = known && status.SystemStatusFlag == 1;
    // Bit 7 di `BatteryFlag` berarti komputer ini tidak punya baterai.
    let on_battery = known && status.ACLineStatus == 0 && status.BatteryFlag & 128 == 0;
    #[cfg(debug_assertions)]
    let on_battery = on_battery || std::env::var_os("SEKILAS_UJI_BATERAI").is_some();
    LEAN.store(cfg.on && on_battery || saving, Relaxed);
    STILL.store(cfg.on && cfg.still && on_battery || saving, Relaxed);
}

/// Pembacaan berkala sebaiknya melambat.
pub fn lean() -> bool {
    LEAN.load(Relaxed)
}

/// Gerakan yang hanya hiasan sebaiknya berhenti.
pub fn still() -> bool {
    STILL.load(Relaxed)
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

/// Yang berjalan adalah jendela pengaturan, bukan widget.
pub fn is_settings() -> bool {
    WAKE_HOOK.get().is_some()
}

pub fn set_main_window(hwnd: HWND) {
    MAIN_WINDOW.store(hwnd.0 as isize, Relaxed);
}

/// Window utama widget. Tidak ada di jendela pengaturan dan saat diuji.
pub fn main_window() -> Option<HWND> {
    Some(HWND(MAIN_WINDOW.load(Relaxed) as *mut _)).filter(|hwnd| !hwnd.is_invalid())
}

/// Meminta thread UI menyegarkan tampilan. Aman dipanggil dari thread mana pun.
pub fn wake() {
    if let Some(hook) = WAKE_HOOK.get() {
        hook();
    }
    if let Some(main) = main_window() {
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

/// Nomor dan nama semua proses, huruf kecil tanpa ".exe".
fn processes() -> Vec<(u32, String)> {
    let mut found = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut entry).is_ok();
        while more {
            let name = fixed_text(&entry.szExeFile).to_lowercase();
            found.push((entry.th32ProcessID, name.strip_suffix(".exe").unwrap_or(&name).into()));
            more = Process32NextW(list, &mut entry).is_ok();
        }
        let _ = CloseHandle(list);
    }
    found
}

/// Nama exe pemilik jendela, tanpa ".exe". Aplikasi Store dicari di balik bingkainya.
pub fn app_of(hwnd: HWND) -> Option<String> {
    unsafe extern "system" fn inside(child: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut (u32, u32)) };
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(child, Some(&mut process)) };
        if process != found.0 {
            found.1 = process;
        }
        (found.1 == 0).into()
    }
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut process)) };
    let name = process_name(process)?;
    if !name.eq_ignore_ascii_case("applicationframehost") {
        return Some(name);
    }
    let mut found = (process, 0);
    let _ = unsafe { EnumChildWindows(hwnd, Some(inside), LPARAM(&raw mut found as isize)) };
    process_name(found.1).or(Some(name))
}

fn process_name(id: u32) -> Option<String> {
    let mut path = [0u16; 600];
    let mut length = path.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        read.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    Some(Path::new(&path).file_stem()?.to_string_lossy().into_owned())
}

pub fn title_of(hwnd: HWND) -> String {
    let mut text = [0u16; 300];
    let length = unsafe { GetWindowTextW(hwnd, &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

/// Folder Unduhan pengguna, di mana pun letaknya.
pub fn downloads() -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let path = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        path.map(PathBuf::from)
    }
}

pub fn running_apps() -> Vec<String> {
    processes().into_iter().map(|(_, name)| name).collect()
}

/// Jendela aplikasi yang terlihat, beserta nama prosesnya. Bagian Windows dan Sekilas sendiri
/// tidak ikut, karena tidak boleh ditutup dari sini.
fn app_windows() -> Vec<(HWND, String)> {
    const KEPT: [&str; 8] = [
        "explorer", "sekilas", "applicationframehost", "textinputhost", "shellexperiencehost", "startmenuexperiencehost", "searchhost",
        "lockapp",
    ];
    unsafe extern "system" fn collect(hwnd: HWND, found: LPARAM) -> BOOL {
        unsafe {
            let titled = GetWindowTextLengthW(hwnd) > 0;
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
            if IsWindowVisible(hwnd).as_bool() && titled && !owned {
                let mut process = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut process));
                (*(found.0 as *mut Vec<(HWND, u32)>)).push((hwnd, process));
            }
        }
        true.into()
    }
    let mut found: Vec<(HWND, u32)> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut found as isize)) };
    let names = processes();
    let named = found.into_iter().filter_map(|(hwnd, id)| Some((hwnd, names.iter().find(|n| n.0 == id)?.1.clone())));
    named.filter(|(_, name)| !KEPT.contains(&name.as_str())).collect()
}

/// Nama proses yang punya jendela untuk ditutup, huruf kecil.
pub fn open_apps() -> Vec<String> {
    app_windows().into_iter().map(|(_, name)| name).collect()
}

/// Meminta semua jendela aplikasi ini tutup, seperti menekan tombol X. Tidak pernah memaksa.
pub fn close_app(name: &str) {
    let name = name.to_lowercase();
    for (hwnd, _) in app_windows().into_iter().filter(|(_, app)| *app == name) {
        let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Membuka program di thread terpisah, supaya taskbar tidak ikut menunggu.
pub fn open(program: &str, arguments: &str) {
    let (program, arguments) = (HSTRING::from(program), HSTRING::from(arguments));
    std::thread::spawn(move || unsafe {
        ShellExecuteW(None, w!("open"), &program, &arguments, None, SW_SHOWNORMAL);
    });
}

/// Menanyakan sebuah folder lewat jendela bawaan Windows. Tidak ada jawaban kalau dibatalkan.
pub fn pick_folder() -> Receiver<String> {
    let (answer, receiver) = channel();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(dialog) = CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) else { return };
        let _ = dialog.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM);
        if dialog.Show(None).is_err() {
            return;
        }
        let Ok(name) = dialog.GetResult().and_then(|item| item.GetDisplayName(SIGDN_FILESYSPATH)) else { return };
        if let Ok(path) = name.to_string() {
            let _ = answer.send(path);
        }
        CoTaskMemFree(Some(name.0.cast()));
        wake();
    });
    receiver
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
