//! Beban dan suhu GPU langsung dari kernel grafis Windows (D3DKMT).
//!
//! Performance counter "GPU Engine" memberi angka yang sama, tapi harus menelusuri ribuan
//! entri per proses. Di sini cukup satu panggilan per engine, dan karena tiap panggilan
//! pun memakan sampai satu milidetik, engine yang menganggur hanya dicek bergiliran.
//! Suhunya berlaku untuk semua merek, tanpa memuat driver NVIDIA ke dalam proses ini.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::Instant;
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{s, w};

const STATISTICS_ADAPTER: i32 = 0;
const STATISTICS_SEGMENT: i32 = 3;
const STATISTICS_NODE: i32 = 5;
const INFO_ADAPTER_PERF_DATA: i32 = 62;

/// Engine dianggap menganggur setelah sekian pembacaan berturut-turut tanpa kerja.
const IDLE_AFTER: u32 = 10;
/// Engine yang menganggur dicek sekali tiap sekian pembacaan. Engine pertama adalah engine 3D,
/// yang paling sering tiba-tiba sibuk.
const IDLE_MAIN: usize = 3;
const IDLE_TURNS: usize = 5;
/// Sebagian besar engine tidak pernah bekerja sama sekali sejak laptop menyala.
const NEVER_USED: usize = 30;

/// `D3DKMT_QUERYSTATISTICS` dari d3dkmthk.h.
#[repr(C)]
struct QueryStatistics {
    kind: i32,
    luid: LUID,
    process: *mut c_void,
    result: [u64; 97],
    node: u32,
}
const _: () = assert!(size_of::<QueryStatistics>() == 0x328);

/// `D3DKMT_OPENADAPTERFROMLUID`.
#[repr(C)]
struct OpenAdapter {
    luid: LUID,
    handle: u32,
}

/// `D3DKMT_QUERYADAPTERINFO`.
#[repr(C)]
struct QueryAdapterInfo {
    handle: u32,
    kind: i32,
    data: *mut c_void,
    size: u32,
}

/// `D3DKMT_ADAPTER_PERFDATA`.
#[repr(C)]
#[derive(Default)]
struct PerfData {
    physical_adapter: u32,
    frequencies: [u64; 5],
    fan_rpm: u32,
    power: u32,
    /// Persepuluh derajat Celsius.
    temperature: u32,
    power_state_override: u8,
}

type Call<T> = unsafe extern "system" fn(*mut T) -> i32;

pub struct Gpus {
    statistics: Call<QueryStatistics>,
    adapter_info: Call<QueryAdapterInfo>,
    adapters: Vec<Adapter>,
    turn: usize,
}

struct Adapter {
    name: Arc<str>,
    segments: u32,
    luid: LUID,
    handle: u32,
    engines: Vec<Engine>,
}

#[derive(Clone)]
struct Engine {
    /// Total waktu kerja pada pembacaan terakhir, dalam 100 ns.
    busy: u64,
    read_at: Instant,
    idle: u32,
}

impl Engine {
    fn due(&self, index: usize, turn: usize) -> bool {
        let pace = match index {
            _ if self.idle < IDLE_AFTER => 1,
            0 => IDLE_MAIN,
            _ if self.busy > 0 => IDLE_TURNS,
            _ => NEVER_USED,
        };
        index % pace == turn % pace
    }

    /// Bagian waktu yang dipakai bekerja sejak pembacaan sebelumnya.
    fn update(&mut self, busy: u64, now: Instant) -> f64 {
        let worked = busy.saturating_sub(self.busy);
        let elapsed = now.duration_since(self.read_at).as_nanos() as f64 / 100.0;
        self.idle = if worked > 0 { 0 } else { self.idle.saturating_add(1) };
        (self.busy, self.read_at) = (busy, now);
        if elapsed > 0.0 { worked as f64 / elapsed } else { 0.0 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub name: Arc<str>,
    pub load: f32,
    pub celsius: Option<f32>,
    /// Memori khusus GPU, dalam byte: terpakai dan totalnya.
    pub memory: Option<(u64, u64)>,
}

impl Gpus {
    pub fn open() -> Option<Self> {
        unsafe {
            let gdi = LoadLibraryExW(w!("gdi32.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let statistics: Call<QueryStatistics> =
                std::mem::transmute(GetProcAddress(gdi, s!("D3DKMTQueryStatistics"))?);
            let adapter_info: Call<QueryAdapterInfo> =
                std::mem::transmute(GetProcAddress(gdi, s!("D3DKMTQueryAdapterInfo"))?);
            let open: Call<OpenAdapter> =
                std::mem::transmute(GetProcAddress(gdi, s!("D3DKMTOpenAdapterFromLuid"))?);

            let mut adapters: Vec<Adapter> = Vec::new();
            let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
            for index in 0.. {
                let Ok(adapter) = factory.EnumAdapters1(index) else { break };
                let Ok(desc) = adapter.GetDesc1() else { continue };
                let name = crate::platform::fixed_text(&desc.Description);
                let name = name.trim();
                // Adapter layar virtual muncul sebagai kembaran GPU aslinya.
                if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || adapters.iter().any(|a| &*a.name == name) {
                    continue;
                }
                let luid = desc.AdapterLuid;
                let Some(result) = query(statistics, luid, STATISTICS_ADAPTER, 0) else { continue };
                // Isinya NbSegments lalu NodeCount, masing-masing 32 bit.
                let nodes = (result[0] >> 32) as usize;
                let mut request = OpenAdapter { luid, handle: 0 };
                let handle = if open(&mut request) == 0 { request.handle } else { 0 };
                let engine = Engine { busy: 0, read_at: Instant::now(), idle: 0 };
                let (name, segments) = (name.into(), result[0] as u32);
                adapters.push(Adapter { name, segments, luid, handle, engines: vec![engine; nodes.min(64)] });
            }
            let mut gpus = Self { statistics, adapter_info, adapters, turn: 0 };
            // Pembacaan pertama hanya jadi pembanding.
            gpus.read(false, false);
            for engine in gpus.adapters.iter_mut().flat_map(|a| &mut a.engines).filter(|e| e.busy == 0) {
                engine.idle = IDLE_AFTER;
            }
            Some(gpus)
        }
    }

    /// Persentase engine tersibuk per GPU sejak pembacaan sebelumnya, seperti Task Manager.
    pub fn read(&mut self, with_temperature: bool, with_memory: bool) -> Vec<Reading> {
        self.turn = self.turn.wrapping_add(1);
        let turn = self.turn;
        let (statistics, adapter_info) = (self.statistics, self.adapter_info);
        self.adapters
            .iter_mut()
            .map(|adapter| {
                let mut load = 0.0f64;
                for (node, engine) in adapter.engines.iter_mut().enumerate() {
                    if !engine.due(node, turn) {
                        continue;
                    }
                    if let Some(result) = query(statistics, adapter.luid, STATISTICS_NODE, node as u32) {
                        load = load.max(engine.update(result[0], Instant::now()));
                    }
                }
                let memory = with_memory.then(|| memory(statistics, adapter.luid, adapter.segments)).flatten();
                Reading {
                    name: adapter.name.clone(),
                    load: (load * 100.0).min(100.0) as f32,
                    memory,
                    celsius: if with_temperature { temperature(adapter_info, adapter.handle) } else { None },
                }
            })
            .collect()
    }
}

#[cfg(test)]
impl Gpus {
    /// Lama pembacaan tiap engine, untuk mencari yang mahal.
    pub fn costs(&self) {
        for adapter in &self.adapters {
            println!("{}: {} engine, {} segmen", adapter.name, adapter.engines.len(), adapter.segments);
            for node in 0..adapter.engines.len() {
                let start = Instant::now();
                let result = query(self.statistics, adapter.luid, STATISTICS_NODE, node as u32);
                let took = start.elapsed().as_secs_f64() * 1000.0;
                println!("  engine {node}: {took:.3} ms, kerja {:?}", result.map(|r| r[0] / 10_000));
            }
            let start = Instant::now();
            temperature(self.adapter_info, adapter.handle);
            println!("  suhu: {:.3} ms", start.elapsed().as_secs_f64() * 1000.0);
        }
    }
}

fn query(call: Call<QueryStatistics>, luid: LUID, kind: i32, node: u32) -> Option<[u64; 97]> {
    let mut request = QueryStatistics { kind, luid, process: std::ptr::null_mut(), result: [0; 97], node };
    (unsafe { call(&mut request) } == 0).then_some(request.result)
}

/// Jumlah semua segmen yang benar-benar ada di GPU, bukan yang meminjam RAM.
fn memory(call: Call<QueryStatistics>, luid: LUID, segments: u32) -> Option<(u64, u64)> {
    // Isinya CommitLimit, BytesCommitted, dan di 32 bit ke-10 penanda memori pinjaman.
    let own = (0..segments.min(16)).filter_map(|id| query(call, luid, STATISTICS_SEGMENT, id)).filter(|r| r[5] as u32 == 0);
    let (used, total) = own.fold((0, 0), |(used, total), r| (used + r[1], total + r[0]));
    (total > 0).then_some((used, total))
}

fn temperature(call: Call<QueryAdapterInfo>, handle: u32) -> Option<f32> {
    let mut data = PerfData::default();
    let mut request = QueryAdapterInfo {
        handle,
        kind: INFO_ADAPTER_PERF_DATA,
        data: (&raw mut data).cast(),
        size: size_of::<PerfData>() as u32,
    };
    // Nol berarti GPU itu tidak melaporkan suhu.
    (handle != 0 && unsafe { call(&mut request) } == 0 && data.temperature > 0)
        .then_some(data.temperature as f32 / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn idle_engines_take_turns_and_wake_up_on_work() {
        let start = Instant::now();
        let mut engine = Engine { busy: 0, read_at: start, idle: 0 };
        for second in 1..=IDLE_AFTER {
            assert!(engine.due(3, 0));
            assert_eq!(engine.update(0, start + Duration::from_secs(second.into())), 0.0);
        }
        // Belum pernah bekerja, jadi gilirannya paling jarang.
        assert!(!engine.due(3, 8));
        assert!(engine.due(3, 33));
        // Setengah detik kerja dalam satu detik, dengan satuan 100 ns.
        let now = engine.read_at + Duration::from_secs(1);
        assert_eq!(engine.update(5_000_000, now), 0.5);
        assert!(engine.due(3, 4));
        engine.idle = IDLE_AFTER;
        assert!(!engine.due(3, 4) && engine.due(3, 8));
        // Engine 3D lebih sering ditengok, walaupun sedang menganggur.
        assert!(!engine.due(0, 4) && engine.due(0, 6));
    }
}
