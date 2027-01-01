//! Riwayat salinan di disk.
//!
//! Satu file per hari, ditambah satu file untuk tiap gambar dan teks panjang. Semuanya dikunci
//! dengan kunci akun Windows pengguna (DPAPI), jadi tidak bisa dibaca akun atau komputer lain.

use super::system::{Content, png_size};
use crate::store::{date_text, parse_date};
use serde::{Deserialize, Serialize};
use std::io::{Error, ErrorKind, Result, Write};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::core::PCWSTR;

/// Teks yang lebih panjang dari ini disimpan di filenya sendiri. Awalnya tetap bisa dicari.
const HEAD: usize = 2000;
const MINUTES_PER_DAY: i64 = 1440;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Text,
    Image,
    Files,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// Sidik isi, sekaligus nama filenya.
    pub hash: String,
    pub kind: Kind,
    /// Kapan disalin, dalam menit sejak 1 Januari 1970 jam lokal.
    pub at: i64,
    /// Awal teksnya, atau alamat file dipisah baris baru.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Jumlah karakter, file, atau byte.
    pub size: u64,
    /// Lebar dan tinggi gambar.
    #[serde(default)]
    pub pixels: (u32, u32),
    /// Tidak ikut terhapus saat waktunya habis atau riwayat dibersihkan.
    #[serde(default)]
    pub pinned: bool,
    /// Isi lengkapnya ada di file sendiri.
    #[serde(default)]
    pub apart: bool,
}

impl Clip {
    fn day(&self) -> i64 {
        self.at.div_euclid(MINUTES_PER_DAY)
    }
}

/// FNV-1a 128 bit. Hanya untuk mengenali isi yang sama, bukan untuk keamanan.
fn hash(kind: Kind, bytes: &[u8]) -> String {
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;
    let start = 0x6C62_272E_07BB_0142_62B8_2175_6295_C58D ^ kind as u128;
    format!("{:032x}", bytes.iter().fold(start, |sum, &b| (sum ^ u128::from(b)).wrapping_mul(PRIME)))
}

fn lock(bytes: &[u8], open: bool) -> Result<Vec<u8>> {
    let size = bytes.len().try_into().map_err(|_| Error::from(ErrorKind::FileTooLarge))?;
    let input = CRYPT_INTEGER_BLOB { cbData: size, pbData: bytes.as_ptr().cast_mut() };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if open {
            CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)?;
        } else {
            CryptProtectData(&input, PCWSTR::null(), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut output)?;
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(HLOCAL(output.pbData.cast()));
        Ok(result)
    }
}

/// Menulis sampai benar-benar di disk, lalu baru mengganti yang lama. Listrik yang mati di
/// tengah jalan tidak merusak riwayat.
fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let draft = path.with_extension("tmp");
    let mut file = std::fs::File::create(&draft)?;
    file.write_all(&lock(bytes, false)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&draft, path)
}

pub struct Store {
    folder: PathBuf,
    /// Dari yang terbaru.
    pub clips: Vec<Clip>,
}

impl Store {
    pub fn open(folder: PathBuf) -> Self {
        let mut days: Vec<(i64, PathBuf)> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "hari"))
            .filter_map(|path| Some((parse_date(path.file_stem()?.to_str()?)?, path)))
            .collect();
        days.sort_by_key(|(day, _)| -day);
        let mut clips: Vec<Clip> = Vec::new();
        for (_, path) in days {
            let read = || serde_json::from_slice::<Vec<Clip>>(&lock(&std::fs::read(&path)?, true)?).map_err(Error::from);
            match read() {
                // Yang sama bisa tercatat dua kali kalau laptop mati saat memindahkannya.
                Ok(found) => {
                    for clip in found {
                        if !clips.iter().any(|c| c.hash == clip.hash) {
                            clips.push(clip);
                        }
                    }
                }
                // Disingkirkan, tidak dihapus, supaya tidak tertimpa salinan berikutnya.
                Err(_) => {
                    let _ = std::fs::rename(&path, path.with_extension("rusak"));
                }
            }
        }
        Self { folder, clips }
    }

    fn apart(&self, hash: &str) -> PathBuf {
        self.folder.join(format!("{hash}.isi"))
    }

    /// Menulis ulang satu hari, atau menghapus filenya kalau sudah kosong.
    fn save_day(&self, day: i64) -> Result<()> {
        let path = self.folder.join(format!("{}.hari", date_text(day)));
        let clips: Vec<&Clip> = self.clips.iter().filter(|c| c.day() == day).collect();
        if clips.is_empty() {
            return match std::fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        write(&path, &serde_json::to_vec(&clips)?)
    }

    /// Mencatat satu salinan di urutan teratas. Isi yang sudah ada cukup dinaikkan.
    pub fn add(&mut self, content: &Content, now: i64) -> Result<()> {
        let (kind, bytes) = match content {
            Content::Text(text) => (Kind::Text, text.as_bytes().to_vec()),
            Content::Image(png) => (Kind::Image, png.clone()),
            Content::Files(files) => (Kind::Files, files.join("\n").into_bytes()),
        };
        let hash = hash(kind, &bytes);
        if self.lift(&hash, now)? {
            return Ok(());
        }
        let text = match content {
            Content::Text(text) => text.chars().take(HEAD).collect(),
            Content::Image(_) => String::new(),
            Content::Files(files) => files.join("\n"),
        };
        let size = match content {
            Content::Text(text) => text.chars().count(),
            Content::Image(png) => png.len(),
            Content::Files(files) => files.len(),
        };
        let pixels = if let Content::Image(png) = content { png_size(png).unwrap_or_default() } else { (0, 0) };
        let apart = kind == Kind::Image || kind == Kind::Text && size > HEAD;
        std::fs::create_dir_all(&self.folder)?;
        if apart {
            write(&self.apart(&hash), &bytes)?;
        }
        self.clips.insert(0, Clip { hash, kind, at: now, text, size: size as u64, pixels, pinned: false, apart });
        self.save_day(now.div_euclid(MINUTES_PER_DAY))
    }

    /// Menaikkan salinan lama ke urutan teratas. `false` kalau belum ada.
    pub fn lift(&mut self, hash: &str, now: i64) -> Result<bool> {
        let Some(index) = self.clips.iter().position(|c| c.hash == hash) else { return Ok(false) };
        let mut clip = self.clips.remove(index);
        let old = clip.day();
        clip.at = now;
        let day = clip.day();
        self.clips.insert(0, clip);
        // Tempat baru ditulis dulu, supaya tidak pernah hilang dari keduanya.
        self.save_day(day)?;
        if old != day {
            self.save_day(old)?;
        }
        Ok(true)
    }

    pub fn content(&self, hash: &str) -> Option<Content> {
        let clip = self.clips.iter().find(|c| c.hash == hash)?;
        let whole = || lock(&std::fs::read(self.apart(hash)).ok()?, true).ok();
        Some(match clip.kind {
            Kind::Text if clip.apart => Content::Text(String::from_utf8(whole()?).ok()?),
            Kind::Text => Content::Text(clip.text.clone()),
            Kind::Image => Content::Image(whole()?),
            Kind::Files => Content::Files(clip.text.lines().map(String::from).collect()),
        })
    }

    pub fn pin(&mut self, hash: &str) -> Result<()> {
        let Some(clip) = self.clips.iter_mut().find(|c| c.hash == hash) else { return Ok(()) };
        clip.pinned = !clip.pinned;
        let day = clip.day();
        self.save_day(day)
    }

    /// Hanya menyimpan yang lolos `keep`.
    fn retain(&mut self, keep: impl Fn(&Clip) -> bool) -> Result<()> {
        let mut gone = Vec::new();
        self.clips.retain(|clip| {
            let stays = keep(clip);
            if !stays {
                gone.push(clip.clone());
            }
            stays
        });
        let mut days: Vec<i64> = gone.iter().map(Clip::day).collect();
        days.dedup();
        let saved = days.into_iter().map(|day| self.save_day(day)).fold(Ok(()), Result::and);
        for clip in gone.iter().filter(|c| c.apart) {
            let _ = std::fs::remove_file(self.apart(&clip.hash));
        }
        saved
    }

    pub fn remove(&mut self, hash: &str) -> Result<()> {
        self.retain(|c| c.hash != hash)
    }

    /// Menghapus semuanya kecuali yang disematkan.
    pub fn clear(&mut self) -> Result<()> {
        self.retain(|c| c.pinned)
    }

    /// Menghapus yang lebih lama dari `days` hari, kecuali yang disematkan.
    pub fn expire(&mut self, days: u32, now: i64) -> Result<()> {
        let oldest = now - i64::from(days) * MINUTES_PER_DAY;
        if self.clips.iter().all(|c| c.pinned || c.at >= oldest) {
            return Ok(());
        }
        self.retain(|c| c.pinned || c.at >= oldest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("sekilas-uji-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }

        fn open(&self) -> Store {
            Store::open(self.0.clone())
        }

        fn files(&self, extension: &str) -> usize {
            let all = std::fs::read_dir(&self.0).unwrap();
            all.filter(|e| e.as_ref().unwrap().path().extension().is_some_and(|e| e == extension)).count()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn text(text: &str) -> Content {
        Content::Text(text.into())
    }

    fn texts(store: &Store) -> Vec<&str> {
        store.clips.iter().map(|c| c.text.as_str()).collect()
    }

    const DAY: i64 = MINUTES_PER_DAY;
    const NOW: i64 = 20_820 * DAY + 600;

    #[test]
    fn everything_survives_a_restart() {
        let folder = Folder::new("simpan");
        let long = "panjang ☕ ".repeat(900);
        let png = super::super::system::tests::png(40, 20);
        let files = Content::Files(vec!["C:\\a b.txt".into(), "D:\\foto.png".into()]);
        let mut store = folder.open();
        store.add(&text("kemarin"), NOW - DAY).unwrap();
        for content in [&text(&long), &Content::Image(png.clone()), &files, &text("baris 1\r\nbaris 2\t")] {
            store.add(content, NOW).unwrap();
        }
        let again = folder.open();
        assert_eq!(again.clips, store.clips);
        assert_eq!((folder.files("hari"), folder.files("isi"), folder.files("tmp")), (2, 2, 0));
        assert_eq!(again.clips[2].pixels, (40, 20));
        assert_eq!(again.clips[3].text.chars().count(), HEAD);
        let whole: Vec<_> = again.clips.iter().map(|c| again.content(&c.hash).unwrap()).collect();
        assert_eq!(whole, [text("baris 1\r\nbaris 2\t"), files, Content::Image(png), text(&long), text("kemarin")]);
        // Tidak ada yang terbaca langsung dari file.
        for entry in std::fs::read_dir(&folder.0).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(!bytes.windows(5).any(|w| w == b"baris" || w == b"panja"));
        }
    }

    #[test]
    fn copying_the_same_thing_again_moves_it_up() {
        let folder = Folder::new("sama");
        let mut store = folder.open();
        store.add(&text("a"), NOW - DAY).unwrap();
        store.add(&text("b"), NOW).unwrap();
        let hash = store.clips[1].hash.clone();
        store.pin(&hash).unwrap();
        store.add(&text("a"), NOW + 1).unwrap();
        assert_eq!(texts(&store), ["a", "b"]);
        assert!(store.clips[0].pinned && folder.files("hari") == 1);
        assert_eq!(folder.open().clips, store.clips);
    }

    #[test]
    fn old_copies_expire_but_pinned_ones_stay() {
        let folder = Folder::new("lama");
        let mut store = folder.open();
        let long = "x".repeat(HEAD + 1);
        for (content, age) in [(text("sematan"), 40), (text(&long), 40), (text("pas 30"), 30), (text("baru"), 1)] {
            store.add(&content, NOW - age * DAY).unwrap();
        }
        let hash = store.clips[3].hash.clone();
        store.pin(&hash).unwrap();
        store.expire(30, NOW).unwrap();
        assert_eq!(texts(&store), ["baru", "pas 30", "sematan"]);
        assert_eq!((folder.files("hari"), folder.files("isi")), (3, 0));
        store.expire(30, NOW + 1).unwrap();
        assert_eq!(texts(&folder.open()), ["baru", "sematan"]);
        store.clear().unwrap();
        assert_eq!(texts(&folder.open()), ["sematan"]);
        store.remove(&hash).unwrap();
        assert_eq!(folder.files("hari"), 0);
    }

    #[test]
    fn a_damaged_day_is_set_aside_not_lost() {
        let folder = Folder::new("rusak");
        let mut store = folder.open();
        store.add(&text("kemarin"), NOW - DAY).unwrap();
        store.add(&text("hari ini"), NOW).unwrap();
        std::fs::write(folder.0.join(format!("{}.hari", date_text(20_820))), b"rusak").unwrap();
        let mut store = folder.open();
        assert_eq!(texts(&store), ["kemarin"]);
        store.add(&text("baru"), NOW).unwrap();
        assert_eq!((texts(&folder.open()), folder.files("rusak")), (vec!["baru", "kemarin"], 1));
    }
}
