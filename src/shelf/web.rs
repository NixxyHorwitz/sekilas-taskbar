//! Mengenali alamat dan potongan halaman web yang ikut terbawa saat menyeret dari browser.

use crate::http;

pub fn is_address(text: &str) -> bool {
    let text = text.trim();
    let known = ["http://", "https://", "mailto:", "ftp://"].iter().any(|s| text.get(..s.len()).is_some_and(|t| t.eq_ignore_ascii_case(s)));
    known && !text.contains(char::is_whitespace)
}

/// "contoh.id/halaman", untuk nama kartunya.
pub fn short(address: &str) -> String {
    let text = address.split_once("://").map_or(address, |(_, rest)| rest);
    let text = text.strip_prefix("www.").unwrap_or(text);
    text.split(['?', '#']).next().unwrap_or(text).trim_end_matches('/').chars().take(80).collect()
}

/// Mengembalikan tanda seperti `&amp;` ke huruf aslinya.
fn plain(text: &str) -> String {
    [("&quot;", "\""), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")].iter().fold(text.into(), |t: String, (a, b)| t.replace(a, b))
}

/// Alamat gambar di potongan HTML, kalau isinya memang hanya satu gambar.
pub fn only_image(html: &str) -> Option<String> {
    let part = html.split_once("<!--StartFragment-->").map_or(html, |(_, rest)| rest);
    let part = part.split("<!--EndFragment-->").next()?;
    let (mut inside, mut words) = (false, String::new());
    for c in part.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => words.push(c),
            _ => {}
        }
    }
    let lower = part.to_ascii_lowercase();
    if !words.replace("&nbsp;", "").trim().is_empty() || lower.matches("<img").count() != 1 {
        return None;
    }
    let tag = &part[lower.find("<img")?..];
    let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
    let at = tag.to_ascii_lowercase().find(" src=")? + 5;
    let quote = tag[at..].chars().next()?;
    let address = match quote {
        '"' | '\'' => tag[at + 1..].split(quote).next()?,
        _ => tag[at..].split_whitespace().next()?,
    };
    Some(plain(address)).filter(|a| is_address(a) || a.starts_with("data:image/"))
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut bits, mut held) = (Vec::with_capacity(text.len() * 3 / 4), 0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push((bits >> held) as u8);
            bits &= (1 << held) - 1;
        }
    }
    Some(bytes)
}

/// Jenis gambar dari beberapa byte pertamanya.
fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    let has = |at: usize, mark: &[u8]| bytes.get(at..at + mark.len()) == Some(mark);
    Some(match () {
        () if has(0, b"\x89PNG") => "png",
        () if has(0, b"\xFF\xD8\xFF") => "jpg",
        () if has(0, b"GIF8") => "gif",
        () if has(0, b"RIFF") && has(8, b"WEBP") => "webp",
        () if has(4, b"ftypavif") => "avif",
        () if has(4, b"ftyphei") => "heic",
        () if has(0, b"BM") => "bmp",
        () if String::from_utf8_lossy(&bytes[..bytes.len().min(300)]).contains("<svg") => "svg",
        () => return None,
    })
}

/// Nama dan isi gambar di alamat itu. Yang ternyata bukan gambar tidak dipakai.
pub fn fetch(address: &str, limit: usize) -> Option<(String, Vec<u8>)> {
    let (name, bytes) = if let Some(data) = address.strip_prefix("data:") {
        let (kind, body) = data.split_once(',')?;
        ("Gambar".to_string(), kind.contains("base64").then(|| from_base64(body))??)
    } else {
        let rest = address.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &address[8..])?;
        let (host, path) = rest.find(['/', '?']).map_or((rest, "/".into()), |at| (&rest[..at], rest[at..].to_string()));
        let path = path.split('#').next()?.to_string();
        // Alamat dengan port atau kata sandi bukan gambar web biasa.
        if host.is_empty() || host.contains([':', '@']) {
            return None;
        }
        let path = if path.starts_with('/') { path } else { format!("/{path}") };
        let file = path.split('?').next()?.rsplit('/').next()?;
        let name = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
        let name = if name.is_empty() { "Gambar".into() } else { decoded(name) };
        (name, http::download(host, &path, limit, |_| {}).ok()?)
    };
    let kind = picture_kind(&bytes)?;
    Some((format!("{name}.{kind}"), bytes))
}

/// "kucing%20lucu" menjadi "kucing lucu".
fn decoded(text: &str) -> String {
    let (raw, mut bytes, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at < raw.len() {
        let code = (raw[at] == b'%').then(|| raw.get(at + 1..at + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        bytes.push(code.unwrap_or(raw[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_picture_is_told_from_text() {
        let html = "Version:0.9\r\n<html><body><!--StartFragment--><a href='x'><img class=\"a\" src=\"https://a.id/k.jpg?a=1&amp;b=2\" alt='<'></a> <!--EndFragment-->";
        assert_eq!(only_image(html).as_deref(), Some("https://a.id/k.jpg?a=1&b=2"));
        assert_eq!(only_image("<img src=https://a.id/k.jpg>").as_deref(), Some("https://a.id/k.jpg"));
        assert!(only_image("<p>halo <img src='https://a.id/k.jpg'></p>").is_none());
        assert!(only_image("<img src='file:///c:/rahasia.png'>").is_none() && only_image("<b></b>").is_none());
    }

    #[test]
    fn addresses_are_recognised() {
        assert!(is_address(" HTTPS://contoh.id ") && is_address("mailto:a@b.c"));
        assert!(!is_address("https://a b") && !is_address("halo") && !is_address("javascript:alert(1)") && !is_address("é"));
        assert_eq!(short("https://www.contoh.id/a/?q=1#x"), "contoh.id/a");
        assert_eq!(decoded("kucing%20lucu%2"), "kucing lucu%2");
    }

    #[test]
    fn inline_pictures_are_read() {
        assert_eq!(from_base64("SGFsbyE=").unwrap(), b"Halo!");
        assert!(from_base64("?").is_none());
        let (name, bytes) = fetch("data:image/gif;base64,R0lGODlhAQABAAAAACw=", 1000).unwrap();
        assert!(name == "Gambar.gif" && bytes.starts_with(b"GIF89a"));
        // Halaman masuk yang dikirim sebagai pengganti gambar, dan alamat di luar https.
        assert!(fetch("data:text/html;base64,SGFsbyE=", 1000).is_none());
        for address in ["http://a.id/x.png", "https://a.id:8443/x.png", "https://u:p@a.id/x.png"] {
            assert!(fetch(address, 1000).is_none());
        }
    }
}
