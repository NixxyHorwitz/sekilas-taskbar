//! Mencari versi baru di halaman rilis GitHub, lalu mengunduh dan memasangnya kalau diminta.
//!
//! Tidak ada yang dipasang tanpa persetujuan pengguna. File yang diunduh harus cocok dengan
//! SHA-256 yang dicatat GitHub sebelum dijalankan.

use crate::{http, install, platform};
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "NixxyHorwitz/sekilas-taskbar";
const FILE: &str = "sekilas.exe";
const MAX_FILE: usize = 64 * 1024 * 1024;
/// Catatan rilis yang ditampilkan.
const MAX_NOTES: usize = 5;
/// Jeda antar pemeriksaan otomatis.
pub const EVERY: Duration = Duration::from_secs(12 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub notes: Vec<String>,
    path: String,
    sha256: String,
}

#[cfg(test)]
impl Release {
    pub fn sample() -> Self {
        let notes = ["Menu klik kanan sendiri: semua pilihan langsung terlihat tanpa submenu", "Pop-up lagu yang lebih ringkas"];
        Self { version: "9.9.9".into(), notes: notes.map(String::from).into(), path: String::new(), sha256: String::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Idle,
    Checking,
    /// Sudah diperiksa, dan ini versi terbaru.
    Current,
    Available(Release),
    /// Persen yang sudah terunduh.
    Downloading(Release, u32),
    Failed(Option<Release>, String),
}

impl Stage {
    pub fn release(&self) -> Option<&Release> {
        match self {
            Self::Available(release) | Self::Downloading(release, _) | Self::Failed(Some(release), _) => Some(release),
            _ => None,
        }
    }
}

static STAGE: Mutex<Stage> = Mutex::new(Stage::Idle);

pub fn stage() -> Stage {
    STAGE.lock().unwrap().clone()
}

fn set(stage: Stage) {
    *STAGE.lock().unwrap() = stage;
    platform::wake();
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

fn parse(json: &[u8]) -> Option<Release> {
    let answer: Answer = serde_json::from_slice(json).ok()?;
    let asset = answer.assets.into_iter().find(|a| a.name == FILE)?;
    let path = asset.browser_download_url.strip_prefix("https://github.com")?;
    path.strip_prefix(&format!("/{REPO}/releases/download/"))?;
    let body = answer.body.unwrap_or_default();
    let notes = body.lines().filter_map(|line| line.trim().strip_prefix("- ")).map(|line| line.replace(['*', '`'], ""));
    Some(Release {
        version: answer.tag_name.trim_start_matches('v').into(),
        notes: notes.take(MAX_NOTES).collect(),
        path: path.into(),
        sha256: asset.digest?.strip_prefix("sha256:")?.to_lowercase(),
    })
}

/// Apakah versi `a` lebih baru dari `b`. Versi yang tidak bisa dibaca dianggap tidak lebih baru.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.split('.').map(|p| p.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b)
}

/// Memeriksa di latar belakang. Hasilnya dibaca lewat [`stage`].
pub fn check() {
    {
        let mut stage = STAGE.lock().unwrap();
        if matches!(*stage, Stage::Checking | Stage::Downloading(..)) {
            return;
        }
        *stage = Stage::Checking;
    }
    std::thread::spawn(|| {
        set(match http::get("api.github.com", &format!("/repos/{REPO}/releases/latest")) {
            Ok(json) => match parse(&json) {
                Some(release) if newer(&release.version, VERSION) => Stage::Available(release),
                Some(_) => Stage::Current,
                None => Stage::Failed(None, "Jawaban GitHub tidak bisa dibaca".into()),
            },
            Err(_) => Stage::Failed(None, "GitHub tidak bisa dihubungi".into()),
        });
    });
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut hash = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) }.ok().ok()?;
    Some(hash.iter().map(|b| format!("{b:02x}")).collect())
}

fn installer(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("sekilas-{version}.exe"))
}

fn download(release: &Release) -> Result<PathBuf, &'static str> {
    let mut shown = 0;
    let data = http::download("github.com", &release.path, MAX_FILE, |percent| {
        if percent != shown {
            shown = percent;
            set(Stage::Downloading(release.clone(), percent));
        }
    });
    let data = data.map_err(|_| "Unduhan terputus")?;
    if sha256(&data).as_deref() != Some(release.sha256.as_str()) {
        return Err("File unduhan rusak, jadi tidak dipasang");
    }
    let path = installer(&release.version);
    std::fs::write(&path, data).map_err(|_| "File tidak bisa disimpan")?;
    Ok(path)
}

/// Mengunduh lalu memasang versi yang tersedia. Pemasangnya menutup proses ini.
pub fn apply() {
    let Some(release) = stage().release().cloned() else { return };
    if matches!(stage(), Stage::Downloading(..)) {
        return;
    }
    // Salinan portabel tidak diganti diam-diam oleh salinan terpasang.
    if !install::is_installed_copy() {
        platform::open(&format!("https://github.com/{REPO}/releases/latest"), "");
        return;
    }
    set(Stage::Downloading(release.clone(), 0));
    std::thread::spawn(move || {
        let started = download(&release).and_then(|path| {
            std::process::Command::new(path).arg("--install").spawn().map_err(|_| "Pemasang tidak bisa dijalankan")
        });
        if let Err(error) = started {
            set(Stage::Failed(Some(release), error.into()));
        }
    });
}

/// Membuang file pemasang setelah pembaruan selesai.
pub fn clean_up() {
    let path = installer(VERSION);
    if path.exists() {
        std::thread::spawn(move || {
            // Pemasangnya butuh sesaat untuk menutup diri.
            std::thread::sleep(Duration::from_secs(5));
            let _ = std::fs::remove_file(path);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(url: &str) -> Vec<u8> {
        serde_json::json!({
            "tag_name": "v2.10.0",
            "body": "## Baru\n- **Menu** baru\n- `Ctrl` + gulir\n\nTeks lain",
            "assets": [
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/x" },
                { "name": FILE, "browser_download_url": url, "digest": "sha256:ABC" },
            ],
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn reads_a_github_release() {
        let url = format!("https://github.com/{REPO}/releases/download/v2.10.0/{FILE}");
        let release = parse(&answer(&url)).unwrap();
        assert_eq!((release.version.as_str(), release.sha256.as_str()), ("2.10.0", "abc"));
        assert_eq!(release.notes, ["Menu baru", "Ctrl + gulir"]);
    }

    #[test]
    fn refuses_files_from_anywhere_else() {
        assert!(parse(&answer("https://example.com/sekilas.exe")).is_none());
        assert!(parse(&answer("https://github.com/orang/lain/releases/download/v9/sekilas.exe")).is_none());
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("2.10.0", "2.9.3") && newer("3.0.0", "2.9.9"));
        assert!(!newer("2.2.0", "2.2.0") && !newer("2.1.9", "2.2.0") && !newer("beta", "1.0.0"));
    }

    #[test]
    fn hashes_like_everyone_else() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(sha256(b"").as_deref(), Some(empty));
    }
}
