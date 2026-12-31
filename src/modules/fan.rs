//! Putaran kipas laptop, digambar sebagai kipas yang ikut berputar.
//!
//! Windows tidak punya cara umum untuk membaca RPM. Yang didukung baru laptop ASUS, lewat
//! driver ACPI bawaannya. Program ini hanya memakai perintah baca (DSTS), tidak pernah
//! mengubah kecepatan kipas.

use super::stats::Sampler;
use super::{Clicked, Detail, Element, Module};
use crate::config::{Config, FanSource};
use std::sync::Arc;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::w;

const CONTROL: u32 = 0x0022_240C;
/// "DSTS": membaca status perangkat.
const READ_STATUS: u32 = 0x5354_5344;
const CPU_FAN: u32 = 0x0011_0013;
const GPU_FAN: u32 = 0x0011_0014;

/// Putaran per menit. Nol berarti kipasnya diam.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fans {
    pub cpu: Option<u32>,
    pub gpu: Option<u32>,
}

impl Fans {
    pub fn rpm(&self, source: FanSource) -> Option<u32> {
        match source {
            FanSource::Cpu => self.cpu,
            FanSource::Gpu => self.gpu,
            FanSource::Fastest => self.cpu.max(self.gpu),
        }
    }
}

pub struct FanSensor(HANDLE);

impl FanSensor {
    pub fn open() -> Option<Self> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let access = GENERIC_READ.0 | GENERIC_WRITE.0;
        let flags = FILE_ATTRIBUTE_NORMAL;
        unsafe { CreateFileW(w!("\\\\.\\ATKACPI"), access, share, None, OPEN_EXISTING, flags, None) }.ok().map(Self)
    }

    /// `None` berarti laptop ini tidak melaporkan putaran kipas.
    pub fn read(&self) -> Option<Fans> {
        let fans = Fans { cpu: self.status(CPU_FAN).and_then(decode), gpu: self.status(GPU_FAN).and_then(decode) };
        (fans.cpu.is_some() || fans.gpu.is_some()).then_some(fans)
    }

    fn status(&self, device: u32) -> Option<u32> {
        // Nama perintah, panjang argumen, lalu dua argumen 32 bit.
        let request = [READ_STATUS, 8, device, 0];
        let (mut reply, mut read) = ([0u32; 4], 0);
        let bytes = size_of_val(&request) as u32;
        unsafe {
            DeviceIoControl(
                self.0,
                CONTROL,
                Some(request.as_ptr().cast()),
                bytes,
                Some(reply.as_mut_ptr().cast()),
                bytes,
                Some(&mut read),
                None,
            )
        }
        .ok()?;
        (read >= 4).then_some(reply[0])
    }
}

impl Drop for FanSensor {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Bit ke-16 menandai perangkatnya ada; 16 bit terbawah adalah putaran dalam ratusan RPM.
fn decode(status: u32) -> Option<u32> {
    let hundreds = status & 0xFFFF;
    (status >> 16 & 1 == 1 && hundreds <= 120).then_some(hundreds * 100)
}

/// Putaran di layar per detik. RPM asli terlalu cepat untuk mata, jadi diperlambat.
fn screen_speed(rpm: u32) -> f32 {
    if rpm == 0 { 0.0 } else { (0.15 + rpm as f32 / 6000.0 * 1.35).min(1.7) }
}

pub struct Fan {
    sampler: Arc<Sampler>,
}

impl Fan {
    pub fn new(sampler: Arc<Sampler>) -> Self {
        Self { sampler }
    }
}

impl Module for Fan {
    fn id(&self) -> &'static str {
        "fan"
    }

    fn name(&self) -> &'static str {
        "Kipas"
    }

    fn view(&self, cfg: &Config, detail: Detail) -> Vec<Element> {
        let rpm = self.sampler.latest.lock().unwrap().fans.and_then(|f| f.rpm(cfg.fan.source));
        let label = match cfg.fan.source {
            FanSource::Fastest => "RPM",
            FanSource::Cpu => "RPM CPU",
            FanSource::Gpu => "RPM GPU",
        };
        let mut look = cfg.look(self.id());
        if detail != Detail::Full {
            (look.label, look.card) = (false, false);
        }
        let (value, widest) = match detail {
            Detail::Full => (rpm.map_or("–".into(), thousands), "8.888"),
            Detail::Compact => (rpm.map_or("–".into(), |n| format!("{},{}k", n / 1000, n % 1000 / 100)), "8,8k"),
            Detail::Mini => (String::new(), ""),
        };
        vec![Element::Fan {
            label: label.into(),
            value,
            widest,
            speed: if cfg.fan.animate { rpm.map_or(0.0, screen_speed) } else { 0.0 },
            look,
            action: 0,
        }]
    }

    fn resting(&self, cfg: &Config) -> bool {
        self.sampler.latest.lock().unwrap().fans.and_then(|f| f.rpm(cfg.fan.source)) == Some(0)
    }

    fn click(&mut self, _action: u32, _cfg: &Config) -> Clicked {
        Clicked::OpenSettings
    }
}

fn thousands(value: u32) -> String {
    if value < 1000 { value.to_string() } else { format!("{}.{:03}", value / 1000, value % 1000) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_what_the_asus_driver_reports() {
        assert_eq!(decode(0x0001_002C), Some(4400));
        assert_eq!(decode(0x0001_0000), Some(0));
        assert_eq!(decode(0), None);
        assert_eq!(decode(0xFFFF_FFFE), None);
        let fans = Fans { cpu: Some(2400), gpu: Some(3100) };
        assert_eq!(fans.rpm(FanSource::Fastest), Some(3100));
        assert_eq!(Fans { cpu: Some(0), gpu: None }.rpm(FanSource::Fastest), Some(0));
    }

    #[test]
    fn faster_fans_look_faster_without_strobing() {
        assert_eq!(screen_speed(0), 0.0);
        assert!(screen_speed(2000) < screen_speed(4400) && screen_speed(4400) < screen_speed(6500));
        // Lima bilah: di atas setengah jarak antar bilah per frame, putarannya terlihat mundur.
        assert!(screen_speed(12_000) * crate::widget::FRAME_MS as f32 / 1000.0 < 0.1);
        assert_eq!(thousands(4400), "4.400");
        assert_eq!(thousands(900), "900");
    }
}
