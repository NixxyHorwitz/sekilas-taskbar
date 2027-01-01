//! Memasang Sekilas untuk pengguna ini: Start Menu, pencarian, Win+R, dan daftar aplikasi
//! di Settings. Semuanya di folder dan registry milik pengguna, jadi tidak perlu hak admin.

use crate::config::Config;
use crate::modules::clipboard;
use crate::widget::MAIN_CLASS;
use crate::{platform, settings, shelf, work};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Error, GUID, HSTRING, Interface, PCWSTR, Result, w};

/// Dipakai instalasi baru untuk memberi tahu pengguna setelah widget tampil.
pub const AFTER_INSTALL: &str = "--installed";

/// Mencopot tanpa bertanya. Setelan dan catatan tidak dihapus.
pub const QUIET: &str = "--quiet";

/// Setelan, tugas dan catatan, serta riwayat fokus.
const DATA_FILES: [&str; 3] = ["config.toml", "todo.json", "riwayat.json"];

/// Riwayat clipboard, catatan Mode Kerja, dan isi rak.
const FOLDERS: [&str; 3] = [clipboard::FOLDER, work::FOLDER, shelf::FOLDER];

const APP_PATH_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\sekilas.exe");
const UNINSTALL_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Sekilas");

fn known_folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None)?;
        let path = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(path.map_err(|_| Error::from(E_FAIL))?.into())
    }
}

fn installed_exe() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_UserProgramFiles)?.join("Sekilas").join("sekilas.exe"))
}

fn shortcut() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_Programs)?.join("Sekilas.lnk"))
}

/// Apakah proses ini salinan yang terpasang, bukan yang dijalankan dari folder lain.
pub fn is_installed_copy() -> bool {
    let current = std::env::current_exe().and_then(std::fs::canonicalize);
    let installed = installed_exe().map(std::fs::canonicalize);
    matches!((current, installed), (Ok(a), Ok(Ok(b))) if a == b)
}

pub fn install() -> Result<()> {
    let source = std::env::current_exe()?;
    let target = installed_exe()?;
    stop_running();
    if !is_installed_copy() {
        std::fs::create_dir_all(target.parent().unwrap())?;
        std::fs::copy(&source, &target)?;
        // Data dari salinan portabel ikut dibawa, tapi tidak menimpa yang sudah terpasang.
        for name in DATA_FILES {
            let (from, to) = (source.with_file_name(name), target.with_file_name(name));
            if !to.exists() && from.exists() {
                std::fs::copy(from, to)?;
            }
        }
    }
    for name in FOLDERS {
        let (from, to) = (source.with_file_name(name), target.with_file_name(name));
        if from.exists() && !to.exists() {
            let _ = copy_folder(&from, &to);
        }
    }
    let config = target.with_file_name("config.toml");
    if let Some(cfg) = std::fs::read_to_string(&config).ok().and_then(|text| Config::upgraded(&text)) {
        cfg.save_to(&config);
    }
    create_shortcut(&target)?;
    // Tanpa ini Windows terus memakai ikon versi lama dari simpanannya.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };

    let exe = target.display().to_string();
    set_text(APP_PATH_KEY, PCWSTR::null(), &exe)?;
    set_text(UNINSTALL_KEY, w!("DisplayName"), "Sekilas")?;
    set_text(UNINSTALL_KEY, w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
    set_text(UNINSTALL_KEY, w!("DisplayIcon"), &exe)?;
    set_text(UNINSTALL_KEY, w!("InstallLocation"), &target.parent().unwrap().display().to_string())?;
    set_text(UNINSTALL_KEY, w!("UninstallString"), &format!("\"{exe}\" --uninstall"))?;
    set_text(UNINSTALL_KEY, w!("QuietUninstallString"), &format!("\"{exe}\" --uninstall {QUIET}"))?;
    set_number(UNINSTALL_KEY, w!("NoModify"), 1)?;
    set_number(UNINSTALL_KEY, w!("NoRepair"), 1)?;
    set_number(UNINSTALL_KEY, w!("EstimatedSize"), (std::fs::metadata(&target)?.len() / 1024) as u32)?;
    if platform::autostart_enabled() {
        platform::set_autostart(Some(&target));
    }
    Command::new(&target).arg(AFTER_INSTALL).spawn()?;
    Ok(())
}

pub fn uninstall(quiet: bool) -> Result<()> {
    let question = w!("Hapus juga setelan, daftar tugas, catatan, riwayat clipboard, rekaman Mode Kerja, dan isi rak Sekilas?\n\nPilih Tidak untuk menyimpannya kalau nanti Sekilas dipasang lagi.");
    let style = MB_YESNOCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND;
    let answer = if quiet { IDNO } else { unsafe { MessageBoxW(None, question, w!("Copot Sekilas"), style) } };
    if answer == IDCANCEL {
        return Ok(());
    }
    stop_running();
    platform::set_autostart(None);
    let _ = std::fs::remove_file(shortcut()?);
    for key in [APP_PATH_KEY, UNINSTALL_KEY] {
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) };
    }
    if is_installed_copy() {
        delete_own_files(&installed_exe()?, answer == IDYES)?;
    }
    Ok(())
}

/// Menyalin folder beserta isinya.
fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for file in std::fs::read_dir(from)?.flatten() {
        let (from, to) = (file.path(), to.join(file.file_name()));
        if from.is_dir() {
            copy_folder(&from, &to)?;
        } else {
            std::fs::copy(from, to)?;
        }
    }
    Ok(())
}

/// Exe yang sedang berjalan tidak bisa menghapus dirinya, jadi `cmd` yang melakukannya sesaat
/// kemudian. Hanya file milik Sekilas yang dihapus, dan foldernya hanya kalau sudah kosong.
fn delete_own_files(exe: &Path, data: bool) -> Result<()> {
    let folder = exe.parent().unwrap();
    let mut names = vec!["sekilas.exe", "config.tmp", "todo.tmp", "riwayat.tmp"];
    let mut folders = String::new();
    if data {
        names.extend(DATA_FILES);
        names.push("config.toml.bak");
        folders = FOLDERS.iter().map(|name| format!(" & rmdir /s /q \"{}\"", folder.join(name).display())).collect();
    }
    let files: String = names.iter().map(|name| format!(" \"{}\"", folder.join(name).display())).collect();
    Command::new("cmd.exe")
        .raw_arg(format!(
            "/d /c \"ping -n 3 127.0.0.1 >nul & del /q{files}{folders} & rmdir \"{}\"\"",
            folder.display()
        ))
        .current_dir(std::env::temp_dir())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    Ok(())
}

/// Menutup Sekilas yang sedang berjalan dan menunggu prosesnya selesai.
fn stop_running() {
    unsafe {
        let mut pids = Vec::from_iter(settings::close_running());
        if let Ok(window) = FindWindowW(MAIN_CLASS, None) {
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            let _ = PostMessageW(window, WM_CLOSE, WPARAM(0), LPARAM(0));
            pids.push(pid);
        }
        for pid in pids {
            if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(process, 5000);
                let _ = CloseHandle(process);
            }
        }
    }
}

fn create_shortcut(target: &Path) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        link.SetWorkingDirectory(&HSTRING::from(target.parent().unwrap().as_os_str()))?;
        link.SetDescription(w!("Pengaturan widget taskbar: cuaca, lagu, to-do, Pomodoro, dan pemantau laptop"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut()?.as_os_str()), true)
    }
}

fn set_text(key: PCWSTR, name: PCWSTR, value: &str) -> Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let bytes = (wide.len() * 2) as u32;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(wide.as_ptr().cast()), bytes) }.ok()
}

fn set_number(key: PCWSTR, name: PCWSTR, value: u32) -> Result<()> {
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_DWORD.0, Some((&raw const value).cast()), 4) }
        .ok()
}
