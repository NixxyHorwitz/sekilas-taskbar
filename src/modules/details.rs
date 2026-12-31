//! Rincian untuk pop-up statistik: beban per inti, proses teratas, memori, dan disk.
//!
//! Hanya dibaca selama pop-upnya terbuka, jadi tidak membebani saat tertutup.

use super::stats::drives;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::{HSTRING, PCWSTR, s, w};

const PROCESSES: u32 = 5;
const CORES: u32 = 8;
/// Ukuran catatan satu inti.
const CORE: usize = 48;
const TOO_SMALL: i32 = 0xC000_0004_u32 as i32;

#[derive(Clone, Debug, Default)]
pub struct Details {
    /// Beban tiap inti, 0.0 sampai 1.0.
    pub cores: Vec<f32>,
    pub ghz: Option<f64>,
    pub threads: u32,
    pub processes: Vec<Process>,
    /// Dalam byte: terpakai dan totalnya.
    pub memory: (u64, u64),
    /// Huruf drive, terpakai, dan totalnya.
    pub drives: Vec<(String, u64, u64)>,
    /// Byte per detik yang dibaca dan ditulis ke disk.
    pub disk: Option<(f64, f64)>,
    pub uptime: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub name: String,
    /// Bagian dari seluruh prosesor, dalam persen.
    pub cpu: f32,
    pub memory: u64,
    /// Berapa proses bernama sama yang dijumlahkan.
    pub count: u32,
}

type Query = unsafe extern "system" fn(u32, *mut u8, u32, *mut u32) -> i32;

pub struct Probe {
    query: Option<Query>,
    buffer: Vec<u64>,
    /// Waktu kerja tiap proses di pembacaan sebelumnya, dalam 100 ns.
    times: HashMap<usize, u64>,
    cores: Vec<[u64; 2]>,
    read_at: Instant,
    counters: Option<Counters>,
}

struct Counters {
    query: isize,
    /// Performa, frekuensi dasar, baca disk, tulis disk.
    counters: [isize; 4],
}

impl Counters {
    fn open() -> Option<Self> {
        let paths = [
            w!("\\Processor Information(_Total)\\% Processor Performance"),
            w!("\\Processor Information(_Total)\\Processor Frequency"),
            w!("\\PhysicalDisk(_Total)\\Disk Read Bytes/sec"),
            w!("\\PhysicalDisk(_Total)\\Disk Write Bytes/sec"),
        ];
        let mut opened = Self { query: 0, counters: [0; 4] };
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut opened.query) != 0 {
                return None;
            }
            for (path, counter) in paths.into_iter().zip(&mut opened.counters) {
                // Yang gagal dibiarkan nol, dan nanti terbaca sebagai tidak ada.
                PdhAddEnglishCounterW(opened.query, path, 0, counter);
            }
            PdhCollectQueryData(opened.query);
        }
        Some(opened)
    }

    fn read(&self) -> [Option<f64>; 4] {
        unsafe { PdhCollectQueryData(self.query) };
        self.counters.map(|counter| {
            let mut value = PDH_FMT_COUNTERVALUE::default();
            let format = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
            let known = counter != 0 && unsafe { PdhGetFormattedCounterValue(counter, format, None, &mut value) } == 0;
            known.then(|| unsafe { value.Anonymous.doubleValue })
        })
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// Angka dari catatan mentah milik kernel.
fn number<const N: usize>(record: &[u8], at: usize) -> u64 {
    let mut bytes = [0; 8];
    bytes[..N].copy_from_slice(&record[at..at + N]);
    u64::from_le_bytes(bytes)
}

impl Probe {
    pub fn open() -> Self {
        let query = unsafe {
            GetModuleHandleW(w!("ntdll.dll")).ok().and_then(|m| GetProcAddress(m, s!("NtQuerySystemInformation")))
        };
        Self {
            query: query.map(|f| unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(f) }),
            buffer: vec![0; 64 * 1024],
            times: HashMap::new(),
            cores: Vec::new(),
            read_at: Instant::now(),
            counters: Counters::open(),
        }
    }

    /// Isi catatan kernel nomor `class`, dibaca ke penampung yang dipakai ulang.
    fn ask(&mut self, class: u32) -> Option<usize> {
        let query = self.query?;
        for _ in 0..4 {
            // Catatan inti menolak penampung yang bukan kelipatan ukurannya, yaitu 48 byte.
            let (mut length, room) = (0, self.buffer.len() * 8 / CORE * CORE);
            match unsafe { query(class, self.buffer.as_mut_ptr().cast(), room as u32, &mut length) } {
                TOO_SMALL => self.buffer.resize(length as usize / 8 + 8 * 1024, 0),
                status if status >= 0 => return Some((length as usize).min(room)),
                _ => return None,
            }
        }
        None
    }

    fn bytes(&self, length: usize) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast(), length) }
    }

    pub fn read(&mut self) -> Details {
        let elapsed = std::mem::replace(&mut self.read_at, Instant::now()).elapsed().as_nanos() as f64 / 100.0;
        let cores = self.read_cores();
        let (threads, processes) = self.read_processes(elapsed * cores.len().max(1) as f64);
        let [performance, frequency, reads, writes] = self.counters.as_ref().map_or([None; 4], Counters::read);
        Details {
            ghz: performance.zip(frequency).map(|(p, f)| p / 100.0 * f / 1000.0).filter(|g| *g > 0.05),
            cores,
            threads,
            processes,
            memory: memory().unwrap_or_default(),
            drives: drives().into_iter().filter_map(|d| space(&d).map(|(used, total)| (d, used, total))).collect(),
            disk: reads.zip(writes),
            uptime: Duration::from_millis(unsafe { GetTickCount64() }),
        }
    }

    fn read_cores(&mut self) -> Vec<f32> {
        let Some(length) = self.ask(CORES) else { return Vec::new() };
        // Tiap inti: waktu diam, waktu kernel (termasuk diam), waktu program, lalu 24 byte lain.
        let now: Vec<[u64; 2]> = self
            .bytes(length)
            .chunks_exact(CORE)
            .map(|c| [number::<8>(c, 0), number::<8>(c, 8) + number::<8>(c, 16)])
            .collect();
        let old = std::mem::replace(&mut self.cores, now.clone());
        now.iter()
            .enumerate()
            .map(|(i, [idle, total])| {
                let Some([old_idle, old_total]) = old.get(i) else { return 0.0 };
                let (idle, total) = (idle.saturating_sub(*old_idle) as f32, total.saturating_sub(*old_total) as f32);
                if total > 0.0 { (1.0 - idle / total).clamp(0.0, 1.0) } else { 0.0 }
            })
            .collect()
    }

    /// `available` adalah waktu kerja semua inti sejak pembacaan sebelumnya, dalam 100 ns.
    fn read_processes(&mut self, available: f64) -> (u32, Vec<Process>) {
        let Some(length) = self.ask(PROCESSES) else { return Default::default() };
        let (mut threads, mut at) = (0, 0);
        let mut times = HashMap::with_capacity(self.times.len());
        let mut found: HashMap<String, Process> = HashMap::new();
        let bytes = self.bytes(length);
        while at + 152 <= bytes.len() {
            // Letak tiap angka mengikuti SYSTEM_PROCESS_INFORMATION di Windows 64 bit.
            let record = &bytes[at..];
            let (next, own_threads) = (number::<4>(record, 0) as usize, number::<4>(record, 4) as u32);
            let (memory, busy) = (number::<8>(record, 8), number::<8>(record, 40) + number::<8>(record, 48));
            let id = number::<8>(record, 80) as usize;
            // Proses nomor nol hanya waktu menganggur.
            if id != 0 {
                threads += own_threads;
                let name = name(number::<2>(record, 56) as usize, number::<8>(record, 64) as usize, bytes);
                let worked = self.times.get(&id).map_or(0, |old| busy.saturating_sub(*old));
                times.insert(id, busy);
                let all = found.entry(name.clone()).or_insert(Process { name, cpu: 0.0, memory: 0, count: 0 });
                all.cpu += (worked as f64 / available.max(1.0) * 100.0) as f32;
                all.memory += memory;
                all.count += 1;
            }
            if next == 0 {
                break;
            }
            at += next;
        }
        self.times = times;
        (threads, found.into_values().collect())
    }
}

/// Nama proses menunjuk ke bagian lain dari penampung yang sama.
fn name(length: usize, address: usize, bytes: &[u8]) -> String {
    let start = address.wrapping_sub(bytes.as_ptr() as usize);
    let text = bytes.get(start..start.saturating_add(length)).filter(|_| address != 0).unwrap_or_default();
    let units: Vec<u16> = text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let name = String::from_utf16_lossy(&units);
    match name.as_str() {
        "" => "Sistem".into(),
        name => name.strip_suffix(".exe").unwrap_or(name).into(),
    }
}

fn memory() -> Option<(u64, u64)> {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some((status.ullTotalPhys - status.ullAvailPhys, status.ullTotalPhys))
}

fn space(drive: &str) -> Option<(u64, u64)> {
    let (mut total, mut free) = (0u64, 0u64);
    let root = HSTRING::from(format!("{drive}:\\"));
    unsafe { GetDiskFreeSpaceExW(&root, None, Some(&mut total), Some(&mut free)) }.ok()?;
    (total > 0).then_some((total - free, total))
}

/// "15,6 GB". Satuannya 1024, seperti di Windows.
pub fn size(bytes: u64) -> String {
    let (mut value, mut unit) = (bytes as f64 / 1024.0 / 1024.0, 0);
    while value >= 999.5 && unit < 2 {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = usize::from(unit > 0 && value < 99.95);
    format!("{value:.decimals$} {}", ["MB", "GB", "TB"][unit]).replace('.', ",")
}

/// "3 j 12 m", atau "2 hari 5 j" kalau sudah lebih dari sehari.
pub fn span(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    match (minutes / 1440, minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m} m"),
        (0, h, m) => format!("{h} j {m} m"),
        (d, h, _) => format!("{d} hari {h} j"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_has_details() {
        let mut probe = Probe::open();
        probe.read();
        // Membuat beban sebentar supaya proses ini sendiri terlihat bekerja.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(250) {
            std::hint::black_box(started.elapsed());
        }
        let details = probe.read();
        assert!(!details.cores.is_empty() && details.cores.iter().all(|c| (0.0..=1.0).contains(c)));
        assert!(details.cores.iter().any(|c| *c > 0.0));
        assert!(details.threads as usize > details.processes.len());
        let own = details.processes.iter().find(|p| p.name.starts_with("sekilas-")).expect("proses ini sendiri");
        assert!(own.cpu > 0.5 && own.memory > 1024 * 1024, "{own:?}");
        let total: f32 = details.processes.iter().map(|p| p.cpu).sum();
        assert!(total < 115.0, "{total}");
        assert!(details.memory.0 < details.memory.1 && details.memory.1 > 1 << 30);
        assert!(details.drives.iter().any(|(d, used, total)| d == "C" && used < total));
        assert!(details.uptime > Duration::from_secs(1));
    }

    #[test]
    fn sizes_and_spans_are_short() {
        assert_eq!([500 << 20, 1600 << 20, 512 << 30, 2 << 40].map(size), ["500 MB", "1,6 GB", "512 GB", "2,0 TB"]);
        assert_eq!([50, 12_000, 200_000].map(|s| span(Duration::from_secs(s))), ["0 m", "3 j 20 m", "2 hari 7 j"]);
    }
}
