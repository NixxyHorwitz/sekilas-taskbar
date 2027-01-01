//! Sekilas: widget modular untuk taskbar Windows 11.
//!
//! Satu exe, dua peran. Tanpa argumen, yang terbuka adalah jendela pengaturan. Dengan
//! `--widget`, yang berjalan adalah widget di taskbar, yang jauh lebih ringan.

#![windows_subsystem = "windows"]

mod canvas;
mod clips;
mod config;
mod cover;
mod desk;
mod http;
mod install;
mod layout;
mod lineup;
mod lyrics;
mod marks;
mod modules;
mod news;
mod paint;
mod platform;
mod popup;
mod render;
mod scene;
mod settings;
mod shelf;
mod sky;
mod sound;
mod store;
mod taskbar;
mod timer;
mod touch;
mod update;
mod web;
mod when;
mod widget;
mod work;

use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{HSTRING, Result, w};

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match arguments.first().map(String::as_str) {
        Some("--install") => install::install(),
        Some("--uninstall") => install::uninstall(arguments.iter().any(|a| a == install::QUIET)),
        Some("--widget") => return widget::run(false),
        Some(install::AFTER_INSTALL) => return widget::run(true),
        Some("--page") => settings::run(arguments.get(1).map_or("", String::as_str)),
        _ => settings::run(""),
    };
    if let Err(error) = &result {
        let text = HSTRING::from(error.message());
        unsafe { MessageBoxW(None, &text, w!("Sekilas"), MB_ICONERROR) };
    }
    result
}
