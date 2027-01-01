//! Melempar isi rak ke aplikasi lain.

use super::catch::{THROWING, format, medium};
use super::{Item, Kind, free_place, safe_name};
use crate::clips::system;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, Result, w};

/// Gambar yang lebih besar dari ini cukup dikirim sebagai file.
const MAX_PICTURE: u64 = 4 << 20;

/// Objek seretan kosong yang mau dititipi bentuk apa pun.
pub fn empty() -> Result<IDataObject> {
    unsafe { SHCreateDataObject(None, None, None) }
}

pub fn put_at(data: &IDataObject, format: u16, index: i32, bytes: &[u8]) {
    let kind = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: TYMED_HGLOBAL.0 as u32 };
    let Some(mut medium) = medium(bytes) else { return };
    unsafe {
        if data.SetData(&kind, &medium, true).is_err() {
            ReleaseStgMedium(&mut medium);
        }
    }
}

pub fn put(data: &IDataObject, format: u16, bytes: &[u8]) {
    put_at(data, format, -1, bytes);
}

/// Daftar letak file dari Windows, yang harus dikembalikan.
struct Spot(*mut ITEMIDLIST);

impl Spot {
    fn of(path: &Path) -> Option<Self> {
        let mut spot = std::ptr::null_mut();
        unsafe { SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut spot, 0, None) }.ok()?;
        (!spot.is_null()).then_some(Self(spot))
    }
}

impl Drop for Spot {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) };
    }
}

/// Objek yang sama dengan yang dibuat Explorer, jadi dimengerti semua aplikasi.
fn files(paths: &[impl AsRef<Path>]) -> Option<IDataObject> {
    let spots: Vec<Spot> = paths.iter().filter_map(|p| Spot::of(p.as_ref())).collect();
    let raw: Vec<*const ITEMIDLIST> = spots.iter().map(|s| s.0.cast_const()).collect();
    if raw.is_empty() {
        return None;
    }
    unsafe { SHCreateShellItemArrayFromIDLists(&raw).ok()?.BindToHandler(None, &BHID_DataObject).ok() }
}

fn put_text(data: &IDataObject, text: &str) {
    let wide: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    put(data, CF_UNICODETEXT.0, &wide);
    // Untuk aplikasi lama. Huruf di luar Latin menjadi tanda tanya.
    let narrow: Vec<u8> = text.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).chain([0]).collect();
    put(data, CF_TEXT.0, &narrow);
}

/// Kepala "HTML Format", yang berisi letak tiap bagiannya.
fn html(fragment: &str) -> Vec<u8> {
    const HEAD: usize = "Version:0.9\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n".len();
    let (open, close) = ("<html><body><!--StartFragment-->", "<!--EndFragment--></body></html>");
    let (start, end) = (HEAD + open.len(), HEAD + open.len() + fragment.len());
    let text = format!(
        "Version:0.9\r\nStartHTML:{HEAD:010}\r\nEndHTML:{:010}\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\n{open}{fragment}{close}\0",
        end + close.len()
    );
    text.into_bytes()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Menyiapkan semua bentuk untuk isi yang dipilih.
pub fn bundle(items: &[Item], folder: &Path) -> Option<IDataObject> {
    let with_files = items.iter().any(Item::has_file);
    if !with_files {
        let data = empty().ok()?;
        let text = items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\r\n");
        put_text(&data, &text);
        if let [Item { kind: Kind::Link, text: address, name, .. }] = items {
            let wide: Vec<u8> = address.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            put(&data, format(w!("UniformResourceLocatorW")), &wide);
            put(&data, format(w!("HTML Format")), &html(&format!("<a href=\"{}\">{}</a>", escape(address), escape(name))));
        }
        return Some(data);
    }
    // Teks yang dilempar bersama file ikut menjadi file.
    let paths: Vec<_> = items
        .iter()
        .filter_map(|item| {
            if item.has_file() {
                return Some(item.place(folder));
            }
            let (end, text) = match item.kind {
                Kind::Link => ("url", format!("[InternetShortcut]\r\nURL={}\r\n", item.text)),
                _ => ("txt", item.text.clone()),
            };
            let name: String = item.name.chars().take(40).collect();
            let path = free_place(folder, &safe_name(&format!("{}.{end}", name.replace(['.', '/', '\\'], " "))));
            std::fs::write(&path, text).ok().map(|()| path)
        })
        .filter(|path| path.exists())
        .collect();
    let data = files(&paths)?;
    // Sebagian aplikasi hanya menerima gambarnya, bukan filenya.
    if let ([path], [Item { kind: Kind::Picture, .. }]) = (&paths[..], items)
        && std::fs::metadata(path).is_ok_and(|m| m.len() <= MAX_PICTURE)
        && let Some((png, dib)) = std::fs::read(path).ok().and_then(|bytes| system::both(&bytes))
    {
        put(&data, format(w!("PNG")), &png);
        put(&data, CF_DIB.0, &dib);
    }
    Some(data)
}

/// Menyeret isi rak sampai dilepas. Mengembalikan `true` kalau ada aplikasi yang menerimanya.
///
/// Selama itu pesan jendela tetap dilayani, jadi pemanggilnya tidak boleh sedang memegang `App`.
pub fn throw(owner: HWND, items: &[Item]) -> bool {
    let Some(data) = bundle(items, &super::folder()) else { return false };
    THROWING.store(true, Relaxed);
    // Tanpa izin memindahkan, supaya file aslinya tidak pernah hilang.
    let result = unsafe { SHDoDragDrop(owner, &data, None, DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0)) };
    THROWING.store(false, Relaxed);
    result.is_ok_and(|effect| effect != DROPEFFECT_NONE)
}

/// Sedang melempar isi rak.
pub fn is_throwing() -> bool {
    THROWING.load(Relaxed)
}

/// Format yang ditawarkan, untuk uji.
#[cfg(test)]
pub fn offers(data: &IDataObject, format: u16) -> bool {
    let kind = FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    windows::Win32::Foundation::S_OK == unsafe { data.QueryGetData(&kind) }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::clips::system::tests::png;
    use crate::shelf::catch::{Found, harvest_into};
    use crate::shelf::tests::place;

    pub fn start() {
        let _ = unsafe { OleInitialize(None) };
    }

    /// Yang dilempar harus bisa ditangkap lagi dalam keadaan utuh.
    #[test]
    fn what_goes_out_can_be_caught() {
        start();
        let (shelf, other) = (place("lempar"), place("lain"));
        std::fs::create_dir_all(&shelf).unwrap();
        std::fs::write(shelf.join("foto.png"), png(6, 4)).unwrap();
        let picture = Item { kind: Kind::Picture, name: "foto.png".into(), path: "foto.png".into(), own: true, ..Item::default() };
        let text = Item { kind: Kind::Text, name: "halo".into(), text: "halo é 日".into(), ..Item::default() };
        let link = Item { kind: Kind::Link, name: "A & B".into(), text: "https://a.id/?a=1&b=2".into(), ..Item::default() };

        let data = bundle(std::slice::from_ref(&picture), &shelf).unwrap();
        assert!([CF_HDROP.0, CF_DIB.0, format(w!("PNG"))].into_iter().all(|f| offers(&data, f)));
        assert_eq!(harvest_into(&data, &shelf), [Found::File { path: "foto.png".into(), own: true }]);

        let data = bundle(std::slice::from_ref(&text), &shelf).unwrap();
        assert_eq!([CF_TEXT, CF_UNICODETEXT, CF_HDROP, CF_DIB].map(|f| offers(&data, f.0)), [true, true, false, false]);
        assert_eq!(harvest_into(&data, &shelf), [Found::Text(text.text.clone())]);

        let data = bundle(std::slice::from_ref(&link), &shelf).unwrap();
        assert_eq!(harvest_into(&data, &shelf), [Found::Link { address: link.text.clone(), title: String::new() }]);

        // Campuran: semuanya menjadi file.
        let data = bundle(&[picture, text, link], &shelf).unwrap();
        let found = harvest_into(&data, &shelf);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(std::fs::read_to_string(shelf.join("A & B.url")).unwrap().contains("URL=https://a.id/?a=1&b=2"));
        assert!(!other.exists());
        std::fs::remove_dir_all(shelf).unwrap();
    }

    #[test]
    fn html_offsets_point_at_the_fragment() {
        let text = String::from_utf8(html("<b>é</b>")).unwrap();
        let at = |name: &str| text.split_once(name).unwrap().1[..10].parse::<usize>().unwrap();
        assert_eq!(&text[at("StartFragment:")..at("EndFragment:")], "<b>é</b>");
        assert!(text[at("StartHTML:")..].starts_with("<html>") && text[..at("EndHTML:")].ends_with("</html>"));
    }
}
