//! Catatan kerja di disk: satu file per hari.

use super::{FOLDER, Session};
use crate::config::{data_file, write_atomic};
use crate::store::{date_text, parse_date};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Perekam dan pop-up bisa menulis bersamaan.
static TURN: Mutex<()> = Mutex::new(());

pub fn folder() -> PathBuf {
    data_file(FOLDER)
}

fn file(folder: &Path, day: i64) -> PathBuf {
    folder.join(format!("{}.json", date_text(day)))
}

pub fn read(folder: &Path, day: i64) -> Vec<Session> {
    let text = std::fs::read_to_string(file(folder, day)).ok();
    text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn change(folder: &Path, day: i64, edit: impl FnOnce(&mut Vec<Session>)) -> std::io::Result<()> {
    let _turn = TURN.lock();
    let path = file(folder, day);
    // File yang rusak disingkirkan, tidak ditimpa.
    if std::fs::read_to_string(&path).is_ok_and(|text| serde_json::from_str::<Vec<Session>>(&text).is_err()) {
        std::fs::rename(&path, path.with_extension("rusak"))?;
    }
    let mut sessions = read(folder, day);
    edit(&mut sessions);
    if sessions.is_empty() {
        return if path.exists() { std::fs::remove_file(path) } else { Ok(()) };
    }
    std::fs::create_dir_all(folder)?;
    write_atomic(&path, &serde_json::to_string(&sessions)?)
}

/// Menyimpan sesi, menggantikan simpanan sebelumnya dari sesi yang sama.
pub fn keep(folder: &Path, session: &Session) -> std::io::Result<()> {
    change(folder, session.day(), |all| {
        all.retain(|s| s.start != session.start);
        all.push(session.clone());
        all.sort_by_key(|s| s.start);
    })
}

pub fn remove(folder: &Path, start: i64) -> std::io::Result<()> {
    change(folder, start.div_euclid(1440), |all| all.retain(|s| s.start != start))
}

/// Jumlah hari yang tercatat.
pub fn days(folder: &Path) -> usize {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files.filter(|f| f.path().file_stem().and_then(|s| parse_date(s.to_str()?)).is_some()).count()
}

/// Menghapus semua catatan.
pub fn clear(folder: &Path) -> std::io::Result<()> {
    let _turn = TURN.lock();
    if folder.exists() { std::fs::remove_dir_all(folder) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_survive_and_can_be_removed() {
        let folder = std::env::temp_dir().join(format!("sekilas-uji-kerja-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let first = Session::example(20_820 * 1440 + 540);
        let second = Session { start: first.end + 30, end: first.end + 90, ..first.clone() };
        for session in [&second, &first, &first] {
            keep(&folder, session).unwrap();
        }
        assert_eq!(read(&folder, 20_820), [first.clone(), second.clone()]);
        assert_eq!((days(&folder), read(&folder, 20_821).len()), (1, 0));
        remove(&folder, first.start).unwrap();
        remove(&folder, second.start).unwrap();
        assert_eq!(days(&folder), 0);
        // Yang rusak tidak ikut hilang.
        std::fs::write(file(&folder, 20_820), "bukan json").unwrap();
        keep(&folder, &first).unwrap();
        assert!(file(&folder, 20_820).with_extension("rusak").exists() && read(&folder, 20_820).len() == 1);
        clear(&folder).unwrap();
        assert!(!folder.exists() && clear(&folder).is_ok());
    }
}
