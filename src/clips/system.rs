//! Membaca dan mengisi clipboard Windows, mengolah gambarnya, dan menekan Ctrl+V.

use crate::cover::Picture;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, SIZE};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, STATFLAG_NONAME, STATSTG};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP, IShellItemImageFactory, SHCreateItemFromParsingName, SHCreateMemStream, SIIGBF_RESIZETOFIT};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows::core::{HSTRING, Interface, PCWSTR, Result, w};

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    /// Dalam format PNG.
    Image(Vec<u8>),
    Files(Vec<String>),
}

pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// Clipboard yang sedang dibuka. Tertutup sendiri saat dibuang.
struct Opened;

impl Opened {
    /// Aplikasi yang menyalin sering masih memegangnya sesaat.
    fn new() -> Option<Self> {
        for _ in 0..20 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Some(Self);
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        None
    }

    fn has(&self, format: u32) -> bool {
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    }

    fn bytes(&self, format: u32) -> Option<Vec<u8>> {
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let start = GlobalLock(memory).cast::<u8>();
            let bytes = (!start.is_null()).then(|| std::slice::from_raw_parts(start, GlobalSize(memory)).to_vec());
            let _ = GlobalUnlock(memory);
            bytes
        }
    }

    fn files(&self) -> Option<Vec<String>> {
        unsafe {
            let drop = HDROP(GetClipboardData(CF_HDROP.0.into()).ok()?.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let files = (0..count).map(|index| {
                let mut name = vec![0u16; DragQueryFileW(drop, index, None) as usize + 1];
                let length = DragQueryFileW(drop, index, Some(&mut name)) as usize;
                String::from_utf16_lossy(&name[..length])
            });
            Some(files.collect::<Vec<_>>()).filter(|files| !files.is_empty())
        }
    }

    fn put(&self, format: u32, bytes: &[u8]) {
        unsafe {
            let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else { return };
            let target = GlobalLock(memory).cast::<u8>();
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
                let _ = GlobalUnlock(memory);
                // Setelah berhasil, memorinya menjadi milik Windows.
                let _ = SetClipboardData(format, HANDLE(memory.0));
            }
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

fn named(name: PCWSTR) -> u32 {
    unsafe { RegisterClipboardFormatW(name) }
}

/// Pemiliknya meminta supaya tidak dicatat, seperti yang dilakukan pengelola kata sandi.
fn is_secret(board: &Opened) -> bool {
    let refused = [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")];
    let allowed = named(w!("CanIncludeInClipboardHistory"));
    refused.into_iter().any(|name| board.has(named(name)))
        || board.has(allowed) && board.bytes(allowed).is_some_and(|b| b.iter().take(4).all(|&b| b == 0))
}

/// Aplikasi lain tidak melepas clipboardnya.
pub struct Busy;

/// Isi clipboard sekarang, atau `None` kalau kosong, rahasia, atau jenisnya tidak dikenal.
pub fn read() -> std::result::Result<Option<Content>, Busy> {
    Opened::new().map(content).ok_or(Busy)
}

fn content(board: Opened) -> Option<Content> {
    if is_secret(&board) {
        return None;
    }
    if board.has(CF_HDROP.0.into()) {
        return board.files().map(Content::Files);
    }
    if board.has(CF_UNICODETEXT.0.into()) {
        let bytes = board.bytes(CF_UNICODETEXT.0.into())?;
        let units = bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0);
        let text = char::decode_utf16(units).map(|c| c.unwrap_or('\u{FFFD}')).collect::<String>();
        return (!text.trim().is_empty()).then_some(Content::Text(text));
    }
    if let Some(mut png) = board.has(named(w!("PNG"))).then(|| board.bytes(named(w!("PNG")))).flatten()
        && let Some(length) = png_length(&png)
    {
        // Memorinya sering lebih besar dari isinya.
        png.truncate(length);
        return Some(Content::Image(png));
    }
    if board.has(CF_BITMAP.0.into()) {
        let bitmap = unsafe {
            let handle = HBITMAP(GetClipboardData(CF_BITMAP.0.into()).ok()?.0);
            factory().ok()?.CreateBitmapFromHBITMAP(handle, HPALETTE::default(), WICBitmapIgnoreAlpha).ok()?
        };
        drop(board);
        return encode(&bitmap.cast().ok()?, false).ok().map(Content::Image);
    }
    None
}

/// `false` kalau clipboardnya tidak bisa dibuka.
pub fn write(content: &Content) -> bool {
    // Gambar diuraikan sebelum clipboard dibuka, supaya aplikasi lain tidak ikut menunggu.
    let dib = match content {
        Content::Image(png) => match dib(png) {
            Ok(dib) => dib,
            Err(_) => return false,
        },
        _ => Vec::new(),
    };
    let Some(board) = Opened::new() else { return false };
    if unsafe { EmptyClipboard() }.is_err() {
        return false;
    }
    let wide = |text: &str| text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    match content {
        Content::Text(text) => board.put(CF_UNICODETEXT.0.into(), &wide(text)),
        Content::Image(png) => {
            board.put(named(w!("PNG")), png);
            board.put(CF_DIB.0.into(), &dib);
        }
        Content::Files(files) => {
            // DROPFILES: letak daftar, titik lepas, lalu penanda bahwa namanya Unicode.
            let mut drop: Vec<u8> = [20u32, 0, 0, 0, 1].into_iter().flat_map(u32::to_le_bytes).collect();
            files.iter().for_each(|file| drop.extend(wide(file)));
            drop.extend([0, 0]);
            board.put(CF_HDROP.0.into(), &drop);
            // Ditempel sebagai salinan, bukan dipindahkan.
            board.put(named(w!("Preferred DropEffect")), &1u32.to_le_bytes());
        }
    }
    true
}

const PNG_MARK: &[u8] = b"\x89PNG\r\n\x1a\n";

fn big_endian(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Panjang PNG sampai bagian penutupnya.
fn png_length(bytes: &[u8]) -> Option<usize> {
    let mut at = bytes.starts_with(PNG_MARK).then_some(PNG_MARK.len())?;
    loop {
        let (length, name) = (big_endian(bytes, at)? as usize, bytes.get(at + 4..at + 8)?);
        at = at.checked_add(length)?.checked_add(12)?;
        if name == b"IEND" {
            return (at <= bytes.len()).then_some(at);
        }
    }
}

pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    bytes.starts_with(PNG_MARK).then(|| Some((big_endian(bytes, 16)?, big_endian(bytes, 20)?)))?
}

/// Harus dipanggil di thread yang sudah menyiapkan COM.
fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn encode(source: &IWICBitmapSource, alpha: bool) -> Result<Vec<u8>> {
    unsafe {
        let stream = CreateStreamOnHGlobal(None, true)?;
        let encoder = factory()?.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, &mut None)?;
        let frame = frame.ok_or_else(windows::core::Error::from_win32)?;
        frame.Initialize(None)?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        frame.SetSize(width, height)?;
        frame.SetPixelFormat(&mut if alpha { GUID_WICPixelFormat32bppBGRA } else { GUID_WICPixelFormat24bppBGR })?;
        frame.WriteSource(source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()?;
        let mut state = STATSTG::default();
        stream.Stat(&mut state, STATFLAG_NONAME)?;
        let memory = GetHGlobalFromStream(&stream)?;
        let bytes = std::slice::from_raw_parts(GlobalLock(memory).cast::<u8>(), state.cbSize as usize).to_vec();
        let _ = GlobalUnlock(memory);
        Ok(bytes)
    }
}

/// Piksel gambar dalam ARGB premultiplied, diperkecil sampai muat di `room` kalau diisi.
fn decode(bytes: &[u8], room: Option<(u32, u32)>) -> Result<(u32, u32, Vec<u8>)> {
    unsafe {
        let factory = factory()?;
        let stream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::from_win32)?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let mut source: IWICBitmapSource = decoder.GetFrame(0)?.cast()?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        if let Some((w, h)) = room {
            let scale = (f64::from(w) / f64::from(width)).min(f64::from(h) / f64::from(height)).min(1.0);
            let fit = |length: u32| ((f64::from(length) * scale).round() as u32).max(1);
            (width, height) = (fit(width), fit(height));
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(&source, width, height, WICBitmapInterpolationModeFant)?;
            source = scaler.cast()?;
        }
        let converter = factory.CreateFormatConverter()?;
        let (format, palette) = (&GUID_WICPixelFormat32bppPBGRA, WICBitmapPaletteTypeCustom);
        converter.Initialize(&source, format, WICBitmapDitherTypeNone, None, 0.0, palette)?;
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        converter.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        Ok((width, height, pixels))
    }
}

/// Gambar kecil untuk daftar.
pub fn thumbnail(png: &[u8], room: (u32, u32)) -> Option<Picture> {
    let (side, _, bytes) = decode(png, Some(room)).ok()?;
    let pixels = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    Some(Picture { side, pixels })
}

/// Bentuk yang dimengerti semua aplikasi. Bagian tembus pandangnya menjadi putih.
fn dib(png: &[u8]) -> Result<Vec<u8>> {
    let (width, height, pixels) = decode(png, None)?;
    let header = [40, width, height, 1 | 32 << 16, 0, pixels.len() as u32, 0, 0, 0, 0];
    let mut dib: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
    dib.reserve(pixels.len());
    for row in pixels.chunks_exact(width as usize * 4).rev() {
        for pixel in row.chunks_exact(4) {
            let white = 255 - pixel[3];
            dib.extend([pixel[0] + white, pixel[1] + white, pixel[2] + white, 255]);
        }
    }
    Ok(dib)
}

/// Mengubah gambar apa pun yang dikenal Windows menjadi PNG. Yang beranimasi dibiarkan.
pub fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))?;
        let decoder = factory().ok()?.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        if decoder.GetFrameCount().ok()? != 1 {
            return None;
        }
        encode(&decoder.GetFrame(0).ok()?.cast().ok()?, true).ok()
    }
}

/// Gambar yang sama sebagai PNG dan sebagai bitmap lama.
pub fn both(bytes: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    Some((to_png(bytes)?, dib(bytes).ok()?))
}

/// Gambar kecil sebuah file seperti di Explorer, atau ikonnya kalau tidak punya. Harus dipanggil di
/// thread dengan COM apartemen tunggal.
pub fn file_picture(path: &Path, side: u32) -> Option<Picture> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: side as i32, cy: side as i32 }, SIIGBF_RESIZETOFIT).ok()?;
        let picture = (|| {
            let source = factory().ok()?.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapUsePremultipliedAlpha).ok()?;
            let (mut width, mut height) = (0, 0);
            source.GetSize(&mut width, &mut height).ok()?;
            let mut bytes = vec![0u8; width as usize * height as usize * 4];
            source.CopyPixels(std::ptr::null(), width * 4, &mut bytes).ok()?;
            let mut pixels: Vec<u32> = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            // Foto sering datang tanpa keterangan tembus pandang sama sekali.
            if pixels.iter().all(|p| p >> 24 == 0) {
                pixels.iter_mut().for_each(|p| *p |= 0xFF00_0000);
            }
            Some(Picture { side: width, pixels })
        })();
        let _ = DeleteObject(bitmap);
        picture
    }
}

fn until(limit: Duration, ready: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !ready() {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    true
}

/// Saat diuji, Ctrl+V hanya boleh ditekan di jendela buatan uji.
#[cfg(debug_assertions)]
fn may_type(target: HWND) -> bool {
    std::env::var("SEKILAS_UJI_TEMPEL").is_ok_and(|hwnd| hwnd == (target.0 as isize).to_string())
}

#[cfg(not(debug_assertions))]
fn may_type(_target: HWND) -> bool {
    true
}

/// Menekan Ctrl+V di `target`, begitu jendela itu di depan dan tombol shortcutnya sudah dilepas.
/// Tanpa menunggu, tombol yang masih ditahan akan terketik di aplikasinya.
pub fn press_paste(target: HWND) {
    const HELD: [VIRTUAL_KEY; 5] = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN];
    let front = || unsafe { GetForegroundWindow() } == target;
    let held = |key: &VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0.into()) } < 0;
    if target.is_invalid() || !may_type(target) || !until(Duration::from_millis(800), front) {
        return;
    }
    if !until(Duration::from_secs(4), || !HELD.iter().any(held)) || !front() {
        return;
    }
    let key = |key, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } },
    };
    let (down, up) = (KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP);
    let strokes = [key(VK_CONTROL, down), key(VK_V, down), key(VK_V, up), key(VK_CONTROL, up)];
    unsafe { SendInput(&strokes, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    /// Separuh kiri merah, separuh kanan biru.
    pub fn png(width: u32, height: u32) -> Vec<u8> {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let pixel = |k: u32| if k % width < width / 2 { [0, 0, 255, 255] } else { [255, 0, 0, 255] };
        let pixels: Vec<u8> = (0..width * height).flat_map(pixel).collect();
        let format = &GUID_WICPixelFormat32bppBGRA;
        let bitmap = unsafe { factory().unwrap().CreateBitmapFromMemory(width, height, format, width * 4, &pixels) }.unwrap();
        encode(&bitmap.cast().unwrap(), false).unwrap()
    }

    #[test]
    fn images_become_png_thumbnails_and_bitmaps() {
        let image = png(300, 100);
        assert_eq!((png_size(&image), png_length(&image)), (Some((300, 100)), Some(image.len())));
        let padded = [image.as_slice(), &[0; 37]].concat();
        assert_eq!(png_length(&padded), Some(image.len()));
        assert_eq!((png_length(&image[..image.len() - 1]), png_length(b"bukan"), png_size(b"bukan")), (None, None, None));

        let small = thumbnail(&image, (60, 60)).unwrap();
        assert_eq!((small.side, small.pixels.len()), (60, 60 * 20));
        assert_eq!((small.pixels[0], small.pixels[59]), (0xFFFF_0000, 0xFF00_00FF));
        assert_eq!(thumbnail(&image, (900, 900)).unwrap().side, 300);

        let dib = dib(&image).unwrap();
        assert_eq!(dib.len(), 40 + 300 * 100 * 4);
        assert_eq!((&dib[40..44], &dib[dib.len() - 4..]), (&[0, 0, 255, 255][..], &[255, 0, 0, 255][..]));
    }
}
