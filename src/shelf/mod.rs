//! Rak file: tempat singgah untuk apa saja yang diseret, sebelum dilempar ke aplikasi lain.
//!
//! File di komputer hanya dicatat letaknya. Yang datang dari web atau dari file sementara disimpan di
//! folder `rak` sampai dihapus dari raknya. Semua pekerjaan disk dan internet ada di satu thread.

pub mod catch;
pub mod throw;
mod web;

use crate::clips::system::{self, Content};
use crate::config::{Config, ShelfConfig, data_file, write_atomic};
use crate::cover::Picture;
use crate::platform;
use crate::store::now;
use catch::Found;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

/// Folder isinya, di sebelah exe.
pub const FOLDER: &str = "rak";
const LIST: &str = "rak.json";
/// Rak adalah tempat singgah, bukan gudang.
const MOST: usize = 200;
const MAX_TEXT: usize = 1 << 20;
/// Gambar dari web yang alamatnya saja diketahui.
const MAX_DOWNLOAD: usize = 64 << 20;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    File,
    Folder,
    Picture,
    Text,
    Link,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    /// Letak filenya. Untuk yang disimpan di folder rak, cukup namanya di sana.
    pub path: String,
    /// Isi teks, atau alamat tautannya.
    pub text: String,
    /// Filenya milik rak, jadi ikut terhapus bersama isinya.
    pub own: bool,
    pub at: i64,
}

impl Item {
    pub fn place(&self, folder: &Path) -> PathBuf {
        if self.own { folder.join(&self.path) } else { PathBuf::from(&self.path) }
    }

    pub fn has_file(&self) -> bool {
        !self.path.is_empty()
    }
}

#[derive(Default)]
pub struct Rack {
    /// Dari yang terbaru.
    pub items: Vec<Item>,
    /// Gambar kecil yang sudah jadi. `None` berarti tidak ada.
    pub pictures: HashMap<u64, Option<Arc<Picture>>>,
    /// Filenya sudah dipindah atau dihapus.
    pub gone: HashSet<u64>,
    /// Yang terakhir dihapus, untuk dikembalikan.
    pub removed: Vec<Item>,
    /// Ada yang sedang diseret di atas modul atau pop-upnya.
    pub over: bool,
    /// Berapa yang masih disimpan atau diunduh.
    pub busy: usize,
    pub problem: Option<String>,
    /// Bertambah tiap ada perubahan.
    pub version: u64,
}

pub enum Job {
    Take(Vec<Found>, ShelfConfig),
    Remove(Vec<u64>),
    Undo,
    /// Menyiapkan gambar kecil dengan sisi sekian piksel.
    Picture(u64, u32),
    /// Memeriksa apakah filenya masih ada.
    Check,
    Copy(Vec<u64>),
}

/// Pegangan ke rak, bisa dipakai di thread mana pun.
#[derive(Clone, Default)]
pub struct Shelf {
    pub rack: Arc<Mutex<Rack>>,
    jobs: Arc<Mutex<Option<Sender<Job>>>>,
}

pub fn folder() -> PathBuf {
    data_file(FOLDER)
}

impl Shelf {
    /// Menyiapkan raknya saat pertama kali dipakai.
    pub fn open(&self) {
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.is_none() {
            let (sender, inbox) = channel();
            let rack = self.rack.clone();
            std::thread::spawn(move || run(folder(), &rack, &inbox));
            *jobs = Some(sender);
        }
    }

    pub fn send(&self, job: Job) {
        if let Some(jobs) = &*self.jobs.lock().unwrap() {
            let _ = jobs.send(job);
        }
    }

    /// Menerima yang baru dilepas.
    pub fn take(&self, found: Vec<Found>, cfg: &Config) {
        if !found.is_empty() {
            self.open();
            self.rack.lock().unwrap().busy += found.len();
            self.send(Job::Take(found, cfg.shelf.clone()));
        }
    }

    pub fn change(&self, edit: impl FnOnce(&mut Rack)) {
        let mut rack = self.rack.lock().unwrap();
        edit(&mut rack);
        rack.version += 1;
        drop(rack);
        platform::wake();
    }
}

fn run(folder: PathBuf, rack: &Mutex<Rack>, inbox: &Receiver<Job>) {
    // Gambar kecil dari Explorer hanya bisa dibuat di apartemen tunggal.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let mut keeper = Keeper::open(folder, rack);
    for job in inbox {
        keeper.work(job);
    }
}

struct Keeper<'a> {
    folder: PathBuf,
    rack: &'a Mutex<Rack>,
    next: u64,
}

/// Nama file yang aman, tanpa bagian folder apa pun.
pub fn safe_name(name: &str) -> String {
    let last = name.rsplit(['\\', '/']).next().unwrap_or_default();
    let clean: String = last.chars().map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    let (stem, end) = clean.rsplit_once('.').filter(|(s, e)| !s.is_empty() && e.len() <= 10).unwrap_or((clean, ""));
    let stem: String = stem.chars().take(100).collect();
    let device = ["CON", "PRN", "AUX", "NUL"].iter().any(|d| stem.eq_ignore_ascii_case(d))
        || stem.len() == 4 && ["COM", "LPT"].iter().any(|d| stem.get(..3).is_some_and(|s| s.eq_ignore_ascii_case(d)));
    let stem = if stem.is_empty() || device { format!("File{stem}") } else { stem };
    if end.is_empty() { stem } else { format!("{stem}.{end}") }
}

pub fn is_picture(name: &str) -> bool {
    let end = name.rsplit_once('.').map(|(_, end)| end.to_lowercase()).unwrap_or_default();
    ["png", "jpg", "jpeg", "gif", "bmp", "webp", "avif", "heic", "tif", "tiff", "jfif", "ico", "svg"].contains(&end.as_str())
}

/// Baris pertama, untuk nama kartunya.
fn first_words(text: &str) -> String {
    text.split_whitespace().take(12).collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

/// Menyalin isi folder. Di disk yang sama cukup menambah nama baru untuk file yang sama.
pub fn duplicate(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        std::fs::create_dir_all(to)?;
        for file in std::fs::read_dir(from)?.flatten() {
            duplicate(&file.path(), &to.join(file.file_name()))?;
        }
        return Ok(());
    }
    std::fs::hard_link(from, to).or_else(|_| std::fs::copy(from, to).map(drop))
}

/// Nama di `folder` yang belum dipakai.
pub fn free_place(folder: &Path, name: &str) -> PathBuf {
    let (stem, end) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    let names = std::iter::once(name.to_string()).chain((2..).map(|k| format!("{stem} ({k}){end}")));
    names.map(|name| folder.join(name)).find(|path| !path.exists()).unwrap()
}

impl<'a> Keeper<'a> {
    fn open(folder: PathBuf, rack: &'a Mutex<Rack>) -> Self {
        let list = folder.join(LIST);
        let text = std::fs::read_to_string(&list).unwrap_or_default();
        let items: Vec<Item> = match serde_json::from_str(&text) {
            Ok(items) => items,
            Err(_) => {
                // Disingkirkan, tidak ditimpa, dan isi foldernya tidak dibersihkan.
                let _ = std::fs::rename(&list, folder.join("rak.rusak"));
                Vec::new()
            }
        };
        let keeper = Self { folder, rack, next: items.iter().map(|i| i.id + 1).max().unwrap_or(1) };
        if !text.is_empty() && list.exists() {
            keeper.tidy(&items);
        }
        keeper.rack.lock().unwrap().items = items;
        keeper.publish(false);
        keeper.check();
        keeper
    }

    /// Membuang file yang sudah tidak ada di daftar.
    fn tidy(&self, items: &[Item]) {
        let kept: HashSet<&str> = items.iter().filter(|i| i.own).map(|i| i.path.as_str()).collect();
        for file in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            let (path, name) = (file.path(), file.file_name());
            let name = name.to_string_lossy();
            if kept.contains(&*name) || name.starts_with("rak.") {
                continue;
            }
            let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
        }
    }

    /// Memberi tahu layar, dan menyimpan daftarnya kalau berubah.
    fn publish(&self, save: bool) {
        let mut rack = self.rack.lock().unwrap();
        rack.version += 1;
        if save {
            let saved = std::fs::create_dir_all(&self.folder)
                .and_then(|()| write_atomic(&self.folder.join(LIST), &serde_json::to_string(&rack.items).unwrap_or_default()));
            if saved.is_err() {
                rack.problem = Some("Raknya tidak bisa disimpan".into());
            }
        }
        drop(rack);
        platform::wake();
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::Take(found, cfg) => {
                for one in found {
                    let item = self.store(one, &cfg);
                    let mut rack = self.rack.lock().unwrap();
                    rack.busy = rack.busy.saturating_sub(1);
                    match item {
                        Ok(item) => {
                            // File yang sama cukup naik ke depan.
                            let same = |old: &Item| !item.own && item.has_file() && old.path.eq_ignore_ascii_case(&item.path)
                                || !item.has_file() && old.text == item.text && old.kind == item.kind;
                            rack.items.retain(|old| !same(old));
                            rack.items.insert(0, item);
                            rack.items.truncate(MOST);
                            rack.problem = None;
                        }
                        Err(problem) => rack.problem = Some(problem),
                    }
                    drop(rack);
                    self.publish(true);
                }
            }
            Job::Remove(ids) => {
                let mut rack = self.rack.lock().unwrap();
                let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut rack.items).into_iter().partition(|i| ids.contains(&i.id));
                // Filenya baru dibuang saat Sekilas menyala lagi, supaya masih bisa dikembalikan.
                (rack.items, rack.removed) = (kept, gone);
                drop(rack);
                self.publish(true);
            }
            Job::Undo => {
                let mut rack = self.rack.lock().unwrap();
                let back = std::mem::take(&mut rack.removed);
                rack.items.extend(back);
                rack.items.sort_by_key(|i| std::cmp::Reverse(i.id));
                drop(rack);
                self.publish(true);
            }
            Job::Picture(id, side) => {
                let item = self.rack.lock().unwrap().items.iter().find(|i| i.id == id).cloned();
                let picture = item.filter(Item::has_file).and_then(|i| system::file_picture(&i.place(&self.folder), side));
                self.rack.lock().unwrap().pictures.insert(id, picture.map(Arc::new));
                self.publish(false);
            }
            Job::Check => self.check(),
            Job::Copy(ids) => {
                let items: Vec<Item> = self.rack.lock().unwrap().items.iter().filter(|i| ids.contains(&i.id)).cloned().collect();
                let files: Vec<String> = items.iter().filter(|i| i.has_file()).map(|i| i.place(&self.folder).display().to_string()).collect();
                let text = items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\r\n");
                let content = if files.is_empty() { Content::Text(text) } else { Content::Files(files) };
                system::write(&content);
            }
        }
    }

    fn check(&self) {
        let items = self.rack.lock().unwrap().items.clone();
        let gone = items.iter().filter(|i| i.has_file() && !i.place(&self.folder).exists()).map(|i| i.id).collect();
        let mut rack = self.rack.lock().unwrap();
        if rack.gone != gone {
            rack.gone = gone;
            drop(rack);
            self.publish(false);
        }
    }

    fn item(&mut self, kind: Kind, name: String) -> Item {
        self.next += 1;
        Item { id: self.next, kind, name, at: now(), ..Item::default() }
    }

    /// Menyimpan isi yang bukan file di komputer ini.
    fn keep(&mut self, name: &str, bytes: &[u8], web: bool) -> Result<Item, String> {
        let place = free_place(&self.folder, &safe_name(name));
        let written = std::fs::create_dir_all(&self.folder).and_then(|()| std::fs::write(&place, bytes));
        written.map_err(|_| "Tidak bisa menyimpan ke rak".to_string())?;
        if web {
            // Tanda yang sama dengan unduhan browser, supaya Windows tetap waspada saat dibuka.
            let _ = std::fs::write(format!("{}:Zone.Identifier", place.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
        }
        let name = place.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let kind = if is_picture(&name) { Kind::Picture } else { Kind::File };
        Ok(Item { path: name.clone(), own: true, ..self.item(kind, name) })
    }

    fn store(&mut self, found: Found, cfg: &ShelfConfig) -> Result<Item, String> {
        match found {
            Found::File { path, own } => {
                let name = Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
                let whole = if own { self.folder.join(&path) } else { PathBuf::from(&path) };
                let kind = if whole.is_dir() { Kind::Folder } else if is_picture(&name) { Kind::Picture } else { Kind::File };
                Ok(Item { path, own, ..self.item(kind, name) })
            }
            Found::Made { name, bytes } => {
                let name = safe_name(&name);
                let end = name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
                // Banyak aplikasi belum bisa membuka gambar jenis baru dari web.
                if cfg.to_png && ["webp", "avif", "heic"].contains(&end.as_str()) && let Some(png) = system::to_png(&bytes) {
                    return self.keep(&format!("{}.png", name.rsplit_once('.').unwrap_or((&name, "")).0), &png, true);
                }
                self.keep(&name, &bytes, true)
            }
            Found::Bitmap(bytes) => {
                let png = system::to_png(&bytes).ok_or("Gambarnya tidak bisa dibaca")?;
                self.keep("Gambar.png", &png, false)
            }
            Found::Image { address, page } => {
                let fetched = if cfg.fetch { web::fetch(&address, MAX_DOWNLOAD) } else { None };
                match fetched {
                    Some((name, bytes)) => self.store(Found::Made { name, bytes }, cfg),
                    // Alamatnya masih berguna walaupun gambarnya tidak bisa diambil.
                    None => self.store(Found::Link { address: if page.is_empty() { address } else { page }, title: String::new() }, cfg),
                }
            }
            Found::Link { address, title } => {
                let name = if title.trim().is_empty() || title == address { web::short(&address) } else { first_words(&title) };
                Ok(Item { text: address, ..self.item(Kind::Link, name) })
            }
            Found::Text(text) if text.len() > MAX_TEXT => self.keep("Teks.txt", text.as_bytes(), false),
            Found::Text(text) => {
                let name = first_words(&text);
                Ok(Item { text, ..self.item(Kind::Text, name) })
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::clips::system::tests::png;

    pub fn place(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("sekilas-uji-rak-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn names_from_outside_are_made_safe() {
        for (given, safe) in [
            ("..\\..\\Startup\\jahat.exe", "jahat.exe"), ("a/b?.png", "b_.png"), ("foto.", "foto"), ("nul.txt", "Filenul.txt"),
            ("", "File"), ("a:b", "a_b"), ("com1", "Filecom1"), ("kucing lucu.webp", "kucing lucu.webp"),
        ] {
            assert_eq!(safe_name(given), safe);
        }
        assert!(safe_name(&format!("{}.jpg", "x".repeat(400))).len() == 104);
    }

    #[test]
    fn things_are_kept_removed_and_brought_back() {
        let folder = place("isi");
        let outside = place("luar");
        std::fs::create_dir_all(&outside).unwrap();
        let local = outside.join("laporan.docx");
        std::fs::write(&local, "x").unwrap();
        let local = local.display().to_string();
        let rack = Mutex::new(Rack::default());
        let mut keeper = Keeper::open(folder.clone(), &rack);
        let found = vec![
            Found::File { path: local.clone(), own: false },
            Found::Made { name: "kucing.png".into(), bytes: png(8, 8) },
            Found::Bitmap(png(4, 4)),
            Found::Text("halo  dunia\nlagi".into()),
            Found::Link { address: "https://contoh.id/a/b?c=1".into(), title: String::new() },
            Found::File { path: local.to_uppercase(), own: false },
            Found::Bitmap(vec![1, 2, 3]),
        ];
        keeper.work(Job::Take(found, ShelfConfig::default()));
        let names = |rack: &Mutex<Rack>| rack.lock().unwrap().items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&rack), ["LAPORAN.DOCX", "contoh.id/a/b", "halo dunia lagi", "Gambar.png", "kucing.png"]);
        assert!(rack.lock().unwrap().problem.is_some());
        // Gambar kecilnya dibuat oleh Explorer.
        let cat = rack.lock().unwrap().items[4].clone();
        keeper.work(Job::Picture(cat.id, 32));
        assert!(rack.lock().unwrap().pictures[&cat.id].is_some());

        keeper.work(Job::Remove(vec![cat.id]));
        assert!(names(&rack).len() == 4 && cat.place(&folder).exists());
        keeper.work(Job::Undo);
        assert_eq!(names(&rack)[4], "kucing.png");
        keeper.work(Job::Remove(vec![cat.id]));

        // Setelah dimulai ulang, file yang sudah dihapus benar-benar dibuang, tapi file pengguna tidak.
        std::fs::remove_file(&local).unwrap();
        let again = Mutex::new(Rack::default());
        Keeper::open(folder.clone(), &again);
        assert_eq!(names(&again), names(&rack));
        assert!(!cat.place(&folder).exists() && folder.join("Gambar.png").exists());
        assert_eq!(again.lock().unwrap().gone.len(), 1);
        for folder in [folder, outside] {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn a_broken_list_does_not_empty_the_folder() {
        let folder = place("rusak");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(LIST), "[{").unwrap();
        std::fs::write(folder.join("penting.png"), "x").unwrap();
        let rack = Mutex::new(Rack::default());
        Keeper::open(folder.clone(), &rack);
        assert!(folder.join("penting.png").exists() && folder.join("rak.rusak").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
