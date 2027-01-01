//! GET lewat HTTPS memakai WinHTTP bawaan Windows, jadi tidak perlu pustaka TLS sendiri.

use std::ffi::c_void;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Networking::WinHttp::*;
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, Result, w};

const MAX_BODY: usize = 256 * 1024;
/// Kode galat Windows untuk jawaban HTTP; 16 bit terakhirnya adalah statusnya.
const STATUS: i32 = 0x8019_0000_u32 as i32;

/// Servernya menjawab, tapi yang dicari tidak ada.
pub fn is_missing(error: &Error) -> bool {
    error.code().0 == STATUS | 404
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() { Err(Error::from_win32()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub fn get(host: &str, path: &str) -> Result<Vec<u8>> {
    download(host, path, MAX_BODY, |_| {})
}

/// Mengambil seluruh isi, sambil melaporkan persen yang sudah diterima. Jawaban yang lebih besar
/// dari `limit` atau terputus di tengah dianggap gagal.
pub fn download(host: &str, path: &str, limit: usize, mut progress: impl FnMut(u32)) -> Result<Vec<u8>> {
    unsafe {
        let session = Handle::new(WinHttpOpen(
            // OpenStreetMap menolak aplikasi yang tidak menyebut versinya.
            &HSTRING::from(concat!("Sekilas/", env!("CARGO_PKG_VERSION"))),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000)?;
        // IPv6 yang macet tidak boleh menahan IPv4. Windows lama tidak mengenal opsi ini.
        let _ = WinHttpSetOption(Some(session.0), WINHTTP_OPTION_IPV6_FAST_FALLBACK, Some(&1u32.to_ne_bytes()));
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;

        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )?;
        if status != 200 {
            return Err(Error::new(HRESULT(STATUS | status as i32), format!("HTTP {status}")));
        }

        // Tidak semua server menyebutkan ukurannya.
        let (mut length, mut size) = (0u32, 4u32);
        let _ = WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut length).cast()),
            &mut size,
            std::ptr::null_mut(),
        );

        let mut body = Vec::new();
        let mut chunk = vec![0u8; 16 * 1024];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read)?;
            if read == 0 {
                let cut = length > 0 && body.len() < length as usize;
                return if cut { Err(Error::new(E_FAIL, "Jawaban terputus")) } else { Ok(body) };
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > limit {
                return Err(Error::new(E_FAIL, "Jawaban terlalu besar"));
            }
            if length > 0 {
                progress((body.len() as u64 * 100 / u64::from(length)).min(100) as u32);
            }
        }
    }
}

/// Mengubah teks bebas menjadi nilai parameter URL.
pub fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
