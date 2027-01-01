//! Menerima yang diseret dari aplikasi lain.
//!
//! Isinya harus diambil sebelum `Drop` selesai, di thread yang juga melayani taskbar. Jadi di sini
//! hanya diambil, dan sisanya dikerjakan thread rak.

use super::{duplicate, folder, free_place, safe_name, web};
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Foundation::{HGLOBAL, HWND, POINT, POINTL, S_OK};
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;
use windows::core::{PCWSTR, Result, implement, w};

/// Lampiran yang lebih besar dari ini tidak diambil, supaya taskbar tidak ikut menunggu.
const MAX_STREAM: usize = 256 << 20;
const MOST_FILES: u32 = 100;

/// Sekilas sendiri yang sedang melempar isi rak, jadi raknya tidak menangkapnya lagi.
pub static THROWING: AtomicBool = AtomicBool::new(false);

/// Satu hal yang dilepas ke rak.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// `own` berarti sudah ada di folder rak dengan nama itu.
    File { path: String, own: bool },
    /// Isi file yang belum ada di disk, misalnya foto dari web atau lampiran surel.
    Made { name: String, bytes: Vec<u8> },
    /// Gambar tanpa nama, dalam format yang dikenal Windows.
    Bitmap(Vec<u8>),
    /// Gambar yang hanya diketahui alamatnya.
    Image { address: String, page: String },
    Link { address: String, title: String },
    Text(String),
}

pub fn format(name: PCWSTR) -> u16 {
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn request(format: u16, index: i32) -> FORMATETC {
    FORMATETC { cfFormat: format, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: index, tymed: (TYMED_HGLOBAL.0 | TYMED_ISTREAM.0) as u32 }
}

fn has(data: &IDataObject, format: u16) -> bool {
    // Jawaban "tidak ada" dari Windows juga termasuk berhasil, jadi harus persis.
    S_OK == unsafe { data.QueryGetData(&request(format, -1)) }
}

unsafe fn whole(memory: HGLOBAL) -> Option<Vec<u8>> {
    unsafe {
        let start = GlobalLock(memory).cast::<u8>();
        let bytes = (!start.is_null()).then(|| std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec());
        let _ = GlobalUnlock(memory);
        bytes
    }
}

fn drain(stream: &IStream) -> Option<Vec<u8>> {
    let (mut all, mut chunk) = (Vec::new(), vec![0u8; 256 * 1024]);
    loop {
        let mut read = 0;
        unsafe { stream.Read(chunk.as_mut_ptr().cast(), chunk.len() as u32, Some(&mut read)) }.ok().ok()?;
        if read == 0 {
            return Some(all);
        }
        all.extend_from_slice(&chunk[..read as usize]);
        if all.len() > MAX_STREAM {
            return None;
        }
    }
}

fn bytes(data: &IDataObject, format: u16, index: i32) -> Option<Vec<u8>> {
    unsafe {
        let mut medium = data.GetData(&request(format, index)).ok()?;
        let bytes = match TYMED(medium.tymed as i32) {
            TYMED_HGLOBAL => whole(medium.u.hGlobal),
            TYMED_ISTREAM => medium.u.pstm.as_ref().and_then(drain),
            _ => None,
        };
        ReleaseStgMedium(&mut medium);
        bytes
    }
}

fn wide(bytes: &[u8]) -> String {
    let units = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0);
    char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect()
}

fn files(data: &IDataObject) -> Vec<String> {
    unsafe {
        let Ok(mut medium) = data.GetData(&request(CF_HDROP.0, -1)) else { return Vec::new() };
        let drop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(drop, u32::MAX, None).min(MOST_FILES);
        let names = (0..count).map(|index| {
            let mut name = vec![0u16; DragQueryFileW(drop, index, None) as usize + 1];
            let length = DragQueryFileW(drop, index, Some(&mut name)) as usize;
            String::from_utf16_lossy(&name[..length])
        });
        let names = names.filter(|n| !n.is_empty()).collect();
        ReleaseStgMedium(&mut medium);
        names
    }
}

/// Bentuk lengkap sebuah letak. Folder yang sama bisa juga ditulis pendek, seperti `NAMAPA~1`.
fn long_form(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.into())
}

/// File di folder sementara biasanya dihapus pemiliknya begitu dilepas, misalnya oleh pembuka zip.
fn is_fleeting(path: &Path, temp: &Path, shelf: &Path) -> bool {
    let path = long_form(path);
    path.starts_with(long_form(temp)) && !path.starts_with(long_form(shelf))
}

fn local(path: String, shelf: &Path) -> Found {
    let place = Path::new(&path);
    // Isi rak yang dilempar lalu ditangkap lagi tetap milik rak.
    if place.parent().is_some_and(|folder| long_form(folder) == long_form(shelf)) {
        return Found::File { path: place.file_name().unwrap_or_default().to_string_lossy().into_owned(), own: true };
    }
    if is_fleeting(place, &std::env::temp_dir(), shelf) {
        let name = safe_name(&place.file_name().unwrap_or_default().to_string_lossy());
        let copy = free_place(shelf, &name);
        if std::fs::create_dir_all(shelf).and_then(|()| duplicate(place, &copy)).is_ok() {
            return Found::File { path: copy.file_name().unwrap_or_default().to_string_lossy().into_owned(), own: true };
        }
    }
    Found::File { path, own: false }
}

/// File yang dititipkan isinya, seperti foto dari browser dan lampiran surel.
fn promised(data: &IDataObject) -> Vec<Found> {
    let Some(list) = bytes(data, format(w!("FileGroupDescriptorW")), -1) else { return Vec::new() };
    let count = list.get(..4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).min(MOST_FILES);
    let contents = format(w!("FileContents"));
    let one = |index: u32| {
        let start = 4 + index as usize * size_of::<FILEDESCRIPTORW>();
        let raw = list.get(start..start + size_of::<FILEDESCRIPTORW>())?;
        let file: FILEDESCRIPTORW = unsafe { std::ptr::read_unaligned(raw.as_ptr().cast()) };
        let (units, flags, size) = (file.cFileName, file.dwFlags, file.nFileSizeLow);
        let name = crate::platform::fixed_text(&units);
        let mut bytes = bytes(data, contents, index as i32).filter(|b| !b.is_empty())?;
        // Memorinya sering lebih besar dari isinya.
        if flags & FD_FILESIZE.0 as u32 != 0 && file.nFileSizeHigh == 0 && size > 0 {
            bytes.truncate(size as usize);
        }
        if name.to_lowercase().ends_with(".url") {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let address = text.lines().find_map(|l| l.trim().strip_prefix("URL="))?.trim().to_string();
            return Some(Found::Link { address, title: name[..name.len() - 4].into() });
        }
        Some(Found::Made { name, bytes })
    };
    (0..count).filter_map(one).collect()
}

/// Melengkapi gambar dari clipboard dengan kepala file, supaya bisa dibaca sebagai BMP.
fn bitmap_file(dib: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let (header, bits, method, used) = (word(0)?, word(12)? >> 16, word(16)?, word(32)?);
    let colors = if used > 0 { used } else if bits <= 8 { 1 << bits } else { 0 };
    let masks = if header == 40 && method == 3 { 12 } else { 0 };
    let start = 14u32.checked_add(header)?.checked_add(masks)?.checked_add(colors.checked_mul(4)?)?;
    let mut file = b"BM".to_vec();
    file.extend((14 + dib.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(start.to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

/// Mengambil bentuk yang paling lengkap dari semua yang ditawarkan.
pub fn harvest(data: &IDataObject) -> Vec<Found> {
    harvest_into(data, &folder())
}

pub fn harvest_into(data: &IDataObject, shelf: &Path) -> Vec<Found> {
    let paths = files(data);
    if !paths.is_empty() {
        return paths.into_iter().map(|path| local(path, shelf)).collect();
    }
    let made = promised(data);
    let html = || bytes(data, format(w!("HTML Format")), -1).map(|b| String::from_utf8_lossy(&b).trim_end_matches('\0').to_string());
    let link = || {
        // Firefox dan Chrome menaruh alamat di baris pertama dan judulnya di baris kedua.
        if let Some(text) = bytes(data, format(w!("text/x-moz-url")), -1).map(|b| wide(&b)) {
            let (address, title) = text.split_once('\n').unwrap_or((&text, ""));
            return Some((address.trim().to_string(), title.trim().to_string()));
        }
        let address = wide(&bytes(data, format(w!("UniformResourceLocatorW")), -1)?);
        Some((address, String::new()))
    };
    // Tautan biasa kalah dari gambar yang ada di dalamnya.
    if made.iter().any(|f| matches!(f, Found::Made { .. })) {
        return made;
    }
    if let Some(png) = bytes(data, format(w!("PNG")), -1) {
        return vec![Found::Bitmap(png)];
    }
    if let Some(file) = [CF_DIBV5.0, CF_DIB.0].into_iter().find_map(|f| bitmap_file(&bytes(data, f, -1)?)) {
        return vec![Found::Bitmap(file)];
    }
    if let Some(address) = html().as_deref().and_then(web::only_image) {
        let page = link().map(|l| l.0).filter(|l| web::is_address(l)).unwrap_or_default();
        return vec![Found::Image { address, page }];
    }
    if !made.is_empty() {
        return made;
    }
    if let Some((address, title)) = link().filter(|l| web::is_address(&l.0)) {
        return vec![Found::Link { address, title }];
    }
    let text = bytes(data, CF_UNICODETEXT.0, -1).map(|b| wide(&b)).filter(|t| !t.trim().is_empty());
    match text {
        Some(text) if web::is_address(&text) => vec![Found::Link { address: text.trim().into(), title: String::new() }],
        Some(text) => vec![Found::Text(text)],
        None => Vec::new(),
    }
}

/// Apakah ada yang bisa diambil, tanpa mengambilnya dulu.
fn welcome(data: &IDataObject) -> bool {
    let named = [w!("FileGroupDescriptorW"), w!("PNG"), w!("text/x-moz-url"), w!("UniformResourceLocatorW"), w!("HTML Format")];
    [CF_HDROP.0, CF_UNICODETEXT.0, CF_DIB.0].into_iter().any(|f| has(data, f)) || named.into_iter().any(|n| has(data, format(n)))
}

/// Yang dikerjakan widget saat ada yang diseret di atas jendelanya.
pub enum Event {
    Enter,
    Leave,
    Drop(Vec<Found>),
}

/// Penerima untuk satu jendela.
#[implement(IDropTarget)]
pub struct Catcher {
    window: HWND,
    tell: fn(HWND, Event),
    /// Menggambar bayangan yang sedang diseret di atas jendela kita.
    helper: Option<IDropTargetHelper>,
    accepts: AtomicBool,
}

impl Catcher {
    /// Jendela yang dihancurkan harus dilepas dulu dengan [`release`].
    pub fn attach(window: HWND, tell: fn(HWND, Event)) -> bool {
        let helper = unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }.ok();
        let target: IDropTarget = Self { window, tell, helper, accepts: AtomicBool::new(false) }.into();
        unsafe { RegisterDragDrop(window, &target) }.is_ok()
    }

    fn effect(&self, offered: DROPEFFECT) -> DROPEFFECT {
        // Dipindahkan berarti aslinya dihapus, jadi itu tidak pernah diterima.
        match self.accepts.load(Relaxed) {
            true if offered.0 & DROPEFFECT_COPY.0 != 0 => DROPEFFECT_COPY,
            true if offered.0 & DROPEFFECT_LINK.0 != 0 => DROPEFFECT_LINK,
            _ => DROPEFFECT_NONE,
        }
    }
}

pub fn release(window: HWND) {
    let _ = unsafe { RevokeDragDrop(window) };
}

impl IDropTarget_Impl for Catcher_Impl {
    fn DragEnter(&self, data: Option<&IDataObject>, _keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.accepts.store(!THROWING.load(Relaxed) && data.is_some_and(welcome), Relaxed);
        let chosen = self.effect(unsafe { *effect });
        unsafe { *effect = chosen };
        if let Some(helper) = &self.helper {
            let _ = unsafe { helper.DragEnter(self.window, data, &POINT { x: at.x, y: at.y }, chosen) };
        }
        if chosen != DROPEFFECT_NONE {
            (self.tell)(self.window, Event::Enter);
        }
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let chosen = self.effect(unsafe { *effect });
        unsafe { *effect = chosen };
        if let Some(helper) = &self.helper {
            let _ = unsafe { helper.DragOver(&POINT { x: at.x, y: at.y }, chosen) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(helper) = &self.helper {
            let _ = unsafe { helper.DragLeave() };
        }
        (self.tell)(self.window, Event::Leave);
        Ok(())
    }

    fn Drop(&self, data: Option<&IDataObject>, _keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let chosen = self.effect(unsafe { *effect });
        if let Some(helper) = &self.helper {
            let _ = unsafe { helper.Drop(data, &POINT { x: at.x, y: at.y }, chosen) };
        }
        let found = data.filter(|_| chosen != DROPEFFECT_NONE).map_or(Vec::new(), harvest);
        unsafe { *effect = if found.is_empty() { DROPEFFECT_NONE } else { chosen } };
        (self.tell)(self.window, Event::Drop(found));
        Ok(())
    }
}

/// Seretan buatan untuk uji: 0 masuk, 1 dilepas, 2 pergi. Lewat penerima yang terdaftar di Windows,
/// jadi pendaftarannya ikut teruji. Isinya satu per baris: `file:`, `teks:`, atau `foto:`.
#[cfg(debug_assertions)]
pub fn pretend(window: HWND, step: isize) {
    use crate::shelf::{Item, throw};
    use windows::Win32::UI::WindowsAndMessaging::GetPropW;
    use windows::core::Interface;
    let text = std::fs::read_to_string(crate::config::data_file("uji-seret.txt")).unwrap_or_default();
    let (kind, rest) = text.trim().split_once(':').unwrap_or_default();
    let data = match kind {
        "file" => throw::bundle(&[Item { path: rest.into(), ..Item::default() }], Path::new("")),
        "foto" => throw::empty().ok().inspect(|data| {
            let html = format!("<!--StartFragment--><img src=\"{rest}\"><!--EndFragment-->");
            throw::put(data, format(w!("HTML Format")), html.as_bytes());
        }),
        _ => throw::bundle(&[Item { text: rest.into(), ..Item::default() }], Path::new("")),
    };
    let raw = unsafe { GetPropW(window, w!("OleDropTargetInterface")) }.0;
    let Some(target) = (unsafe { IDropTarget::from_raw_borrowed(&raw) }) else { return };
    let (at, mut effect) = (POINTL::default(), DROPEFFECT(7));
    let _ = unsafe {
        match step {
            0 => target.DragEnter(data.as_ref(), MODIFIERKEYS_FLAGS(1), at, &mut effect),
            1 => target.Drop(data.as_ref(), MODIFIERKEYS_FLAGS(0), at, &mut effect),
            _ => target.DragLeave(),
        }
    };
}

/// Menyiapkan isi untuk dititipkan ke objek seretan. Pemiliknya berpindah ke penerima.
pub fn medium(bytes: &[u8]) -> Option<STGMEDIUM> {
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc};
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).ok()?;
        let target = GlobalLock(memory).cast::<u8>();
        if target.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
        let _ = GlobalUnlock(memory);
        Some(STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: memory }, pUnkForRelease: ManuallyDrop::new(None) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shelf::tests::place;
    use crate::shelf::throw;

    fn offer(formats: &[(u16, Vec<u8>)]) -> IDataObject {
        let data = throw::empty().unwrap();
        for (format, bytes) in formats {
            throw::put(&data, *format, bytes);
        }
        data
    }

    fn wide_bytes(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
    }

    fn descriptor(name: &str, size: usize) -> Vec<u8> {
        let mut file = FILEDESCRIPTORW { dwFlags: FD_FILESIZE.0 as u32, nFileSizeLow: size as u32, ..Default::default() };
        let mut units = [0u16; 260];
        name.encode_utf16().zip(units.iter_mut()).for_each(|(from, to)| *to = from);
        file.cFileName = units;
        let raw = unsafe { std::slice::from_raw_parts((&raw const file).cast::<u8>(), size_of::<FILEDESCRIPTORW>()) };
        [&1u32.to_le_bytes()[..], raw].concat()
    }

    /// Bentuk yang sama dengan yang ditawarkan Chrome saat sebuah foto diseret.
    #[test]
    fn a_web_photo_arrives_as_a_file() {
        throw::tests::start();
        let html = b"<!--StartFragment--><img src=\"https://a.id/k.jpg\"><!--EndFragment-->".to_vec();
        let address = wide_bytes("https://a.id/k.jpg");
        let data = offer(&[
            (format(w!("FileGroupDescriptorW")), descriptor("k.jpg", 5)),
            (format(w!("HTML Format")), html.clone()),
            (format(w!("text/x-moz-url")), wide_bytes("https://a.id/hal\nJudul")),
            (CF_UNICODETEXT.0, address.clone()),
        ]);
        throw::put_at(&data, format(w!("FileContents")), 0, b"FOTO!!!");
        assert!(welcome(&data));
        assert_eq!(harvest(&data), [Found::Made { name: "k.jpg".into(), bytes: b"FOTO!".to_vec() }]);
        // Tanpa isi filenya, tinggal alamatnya.
        let data = offer(&[(format(w!("HTML Format")), html), (format(w!("text/x-moz-url")), wide_bytes("https://a.id/hal\nJudul"))]);
        assert_eq!(harvest(&data), [Found::Image { address: "https://a.id/k.jpg".into(), page: "https://a.id/hal".into() }]);
    }

    #[test]
    fn links_text_and_pictures_are_recognised() {
        throw::tests::start();
        let link = offer(&[(format(w!("text/x-moz-url")), wide_bytes("https://a.id/hal\nJudul")), (CF_UNICODETEXT.0, wide_bytes("https://a.id/hal"))]);
        assert_eq!(harvest(&link), [Found::Link { address: "https://a.id/hal".into(), title: "Judul".into() }]);
        let shortcut = offer(&[(format(w!("FileGroupDescriptorW")), descriptor("Judul.url", 0))]);
        throw::put_at(&shortcut, format(w!("FileContents")), 0, b"[InternetShortcut]\r\nURL=https://a.id\r\n");
        assert_eq!(harvest(&shortcut), [Found::Link { address: "https://a.id".into(), title: "Judul".into() }]);
        assert_eq!(harvest(&offer(&[(CF_UNICODETEXT.0, wide_bytes("halo\ndunia"))])), [Found::Text("halo\ndunia".into())]);
        assert!(harvest(&offer(&[(CF_UNICODETEXT.0, wide_bytes("  "))])).is_empty() && !welcome(&offer(&[])));
        // Dua piksel: merah dan biru.
        let dib: Vec<u8> = [40u32, 2, 1, 1 | 32 << 16, 0, 8, 0, 0, 0, 0, 0xFF_0000, 0xFF].into_iter().flat_map(u32::to_le_bytes).collect();
        let found = harvest(&offer(&[(CF_DIB.0, dib)]));
        let [Found::Bitmap(file)] = &found[..] else { panic!("{found:?}") };
        let png = crate::clips::system::to_png(file).unwrap();
        assert_eq!(crate::clips::system::png_size(&png), Some((2, 1)));
    }

    #[test]
    fn fleeting_files_are_saved_first() {
        let (shelf, zip) = (place("tangkap"), place("zip"));
        std::fs::create_dir_all(zip.join("dalam")).unwrap();
        std::fs::write(zip.join("dalam\\a.txt"), "isi").unwrap();
        let found = local(zip.join("dalam").display().to_string(), &shelf);
        std::fs::remove_dir_all(&zip).unwrap();
        assert_eq!(found, Found::File { path: "dalam".into(), own: true });
        assert_eq!(std::fs::read_to_string(shelf.join("dalam\\a.txt")).unwrap(), "isi");
        assert_eq!(local(shelf.join("dalam").display().to_string(), &shelf), found);
        assert_eq!(local("C:\\Windows\\win.ini".into(), &shelf), Found::File { path: "C:\\Windows\\win.ini".into(), own: false });
        std::fs::remove_dir_all(shelf).unwrap();
    }
}
