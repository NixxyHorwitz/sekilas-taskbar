//! Menanam manifest, ikon, dan info versi ke dalam exe.
//!
//! Toolchain GNU tidak membawa kompiler resource, jadi file `.res` ditulis langsung di sini
//! lalu diubah menjadi objek oleh `cvtres.exe`, yang selalu ada di Windows bersama .NET.

use std::path::PathBuf;
use std::process::Command;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

// Deklarasi Windows 10/11 wajib: tanpa itu window layered tidak bisa jadi anak taskbar.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Sekilas" version="1.0.0.0"/>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
  </windowsSettings></application>
  <dependency><dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly></dependency>
</assembly>"#;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/sekilas.ico");

    // File .res selalu diawali satu resource kosong.
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    icon(&mut res, &std::fs::read("assets/sekilas.ico").expect("ikon tidak ditemukan"));
    resource(&mut res, RT_VERSION, 1, &version_info());
    resource(&mut res, RT_MANIFEST, 1, MANIFEST.as_bytes());

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let (res_path, obj_path) = (out.join("sekilas.res"), out.join("sekilas.res.o"));
    std::fs::write(&res_path, res).unwrap();
    let windows = std::env::var("windir").unwrap_or("C:\\Windows".into());
    let status = Command::new(format!("{windows}\\Microsoft.NET\\Framework64\\v4.0.30319\\cvtres.exe"))
        .args(["/NOLOGO", "/MACHINE:X64"])
        .arg(format!("/OUT:{}", obj_path.display()))
        .arg(&res_path)
        .status()
        .expect("cvtres.exe tidak bisa dijalankan");
    assert!(status.success(), "cvtres.exe gagal");
    println!("cargo:rustc-link-arg-bins={}", obj_path.display());

    // `webbrowser` (dibawa egui) meminta pustaka shlwapi, yang tidak ada di toolchain GNU.
    // Fungsinya sudah tersedia lewat pustaka lain, jadi arsip kosong cukup untuk penaut.
    std::fs::write(out.join("libshlwapi.a"), b"!<arch>\n").unwrap();
    println!("cargo:rustc-link-search=native={}", out.display());
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for value in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(value.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    let (flags, language): (u16, u16) = if kind == 0 { (0, 0) } else { (0x1030, 0x0409) };
    out.extend(flags.to_le_bytes());
    out.extend(language.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data);
    pad(out);
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// Memecah .ico menjadi satu resource per ukuran, plus daftar isinya.
fn icon(out: &mut Vec<u8>, ico: &[u8]) {
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    for id in 1..=count {
        let entry = &ico[6 + 16 * (id as usize - 1)..][..16];
        let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        resource(out, RT_ICON, id, &ico[field(12)..][..field(8)]);
        group.extend(&entry[..12]);
        group.extend(id.to_le_bytes());
    }
    resource(out, RT_GROUP_ICON, 1, &group);
}

/// `VS_VERSIONINFO`. Nama di sini yang tampil di Task Manager dan daftar aplikasi startup.
fn version_info() -> Vec<u8> {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().unwrap()).collect();
    let (high, low) = (parts[0] << 16 | parts[1], parts[2] << 16);
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", "Sekilas"),
        ("ProductName", "Sekilas"),
        ("InternalName", "sekilas"),
        ("OriginalFilename", "sekilas.exe"),
        ("FileVersion", &version),
        ("ProductVersion", &version),
    ]
    .into_iter()
    .map(|(key, value)| block(key, Value::Text(value), &[]))
    .collect();
    let table = block("040904B0", Value::None, &strings);
    let translation = block("Translation", Value::Binary(&[0x09, 0x04, 0xB0, 0x04]), &[]);
    block(
        "VS_VERSION_INFO",
        Value::Binary(&fixed),
        &[
            block("StringFileInfo", Value::None, &[table]),
            block("VarFileInfo", Value::None, &[translation]),
        ],
    )
}

enum Value<'a> {
    None,
    Text(&'a str),
    Binary(&'a [u8]),
}

fn block(key: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let wide = |s: &str| -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
    // Panjang teks dihitung dalam karakter, panjang biner dalam byte.
    let (data, length, text) = match value {
        Value::None => (Vec::new(), 0, 1u16),
        Value::Text(s) => (wide(s), wide(s).len() / 2, 1),
        Value::Binary(b) => (b.to_vec(), b.len(), 0),
    };
    let mut out = vec![0, 0];
    out.extend((length as u16).to_le_bytes());
    out.extend(text.to_le_bytes());
    out.extend(wide(key));
    pad(&mut out);
    out.extend(data);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let total = out.len() as u16;
    out[..2].copy_from_slice(&total.to_le_bytes());
    out
}
