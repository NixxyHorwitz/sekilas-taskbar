//! Bunyi Pomodoro. Dibuat langsung dari gelombang sinus, jadi tidak perlu file audio.

use crate::config::{Chime, PomodoroConfig};
use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT};
use windows::core::PCWSTR;

const RATE: u32 = 44_100;

#[derive(Clone, Copy, PartialEq)]
pub enum Event {
    /// Sesi fokus selesai, waktunya istirahat.
    Break,
    /// Istirahat selesai, waktunya fokus lagi.
    Focus,
}

/// Memutar bunyi di thread sendiri. Tidak menunggu sampai selesai.
pub fn play(cfg: &PomodoroConfig, event: Event) {
    let wave = wave(cfg.chime, event, cfg.volume);
    std::thread::spawn(move || {
        // Bunyi dari memori harus diputar sampai habis sebelum datanya dibuang.
        let _ = unsafe { PlaySoundW(PCWSTR(wave.as_ptr().cast()), None, SND_MEMORY | SND_NODEFAULT) };
    });
}

/// Nada (Hz) dan waktu mulainya (detik). Turun untuk istirahat, naik untuk kembali fokus.
fn notes(chime: Chime, event: Event) -> Vec<(f32, f32)> {
    let mut pitches = match chime {
        Chime::Bell => vec![1046.5, 784.0, 523.3],
        Chime::Soft => vec![659.3, 523.3, 392.0],
        Chime::Digital => vec![1318.5, 1046.5],
    };
    if event == Event::Focus {
        pitches.reverse();
    }
    let step = if chime == Chime::Digital { 0.13 } else { 0.22 };
    let mut notes: Vec<_> = pitches.into_iter().enumerate().map(|(i, hz)| (hz, i as f32 * step)).collect();
    if chime == Chime::Digital {
        // Bunyi pendek diulang supaya tetap terdengar dari jauh.
        let again: Vec<_> = notes.iter().map(|&(hz, at)| (hz, at + 0.42)).collect();
        notes.extend(again);
    }
    notes
}

fn wave(chime: Chime, event: Event, volume: u32) -> Vec<u8> {
    let (fade, overtones): (f32, &[(f32, f32)]) = match chime {
        // Pasangan (kelipatan nada, kekuatan). Kelipatan tidak bulat memberi warna lonceng.
        Chime::Bell => (0.55, &[(1.0, 1.0), (2.0, 0.45), (2.76, 0.25), (5.4, 0.1)]),
        Chime::Soft => (0.7, &[(1.0, 1.0), (2.0, 0.12)]),
        Chime::Digital => (0.07, &[(1.0, 1.0), (3.0, 0.2)]),
    };
    let notes = notes(chime, event);
    let seconds = notes.iter().map(|n| n.1).fold(0.0, f32::max) + fade * 5.0;
    let strength: f32 = overtones.iter().map(|o| o.1).sum();
    let mut samples: Vec<f32> = (0..(seconds * RATE as f32) as u32)
        .map(|i| {
            let now = i as f32 / RATE as f32;
            notes
                .iter()
                .filter(|(_, start)| now >= *start)
                .map(|(hz, start)| {
                    let age = now - start;
                    let envelope = (age / 0.006).min(1.0) * (-age / fade).exp();
                    let tone: f32 =
                        overtones.iter().map(|(k, v)| v * (std::f32::consts::TAU * hz * k * age).sin()).sum();
                    envelope * tone / strength
                })
                .sum()
        })
        .collect();
    let peak = samples.iter().fold(0.001f32, |m, s| m.max(s.abs()));
    let gain = 0.8 * volume.min(100) as f32 / 100.0 / peak;
    samples.iter_mut().for_each(|s| *s *= gain);

    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1u16, 1].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([RATE, RATE * 2].iter().flat_map(|v| v.to_le_bytes()));
    out.extend([2u16, 16].iter().flat_map(|v| v.to_le_bytes()));
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(wave: &[u8]) -> i32 {
        wave[44..].chunks_exact(2).map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])).abs()).max().unwrap()
    }

    #[test]
    fn waves_are_valid_audible_and_end_quietly() {
        for chime in [Chime::Bell, Chime::Soft, Chime::Digital] {
            let wave = wave(chime, Event::Break, 100);
            assert_eq!(u32::from_le_bytes(wave[40..44].try_into().unwrap()) as usize, wave.len() - 44);
            assert!((25_000..=27_000).contains(&peak(&wave)), "{chime:?}");
            // Akhirnya harus nyaris hening, supaya tidak terdengar bunyi "klik".
            assert!(peak(&[vec![0; 44], wave[wave.len() - 200..].to_vec()].concat()) < 600, "{chime:?}");
            assert!((wave.len() as f32) < 5.0 * RATE as f32 * 2.0);
        }
        assert_eq!(peak(&wave(Chime::Bell, Event::Break, 0)), 0);
    }

    #[test]
    fn break_and_focus_sound_different() {
        for chime in [Chime::Bell, Chime::Soft, Chime::Digital] {
            assert_ne!(notes(chime, Event::Break), notes(chime, Event::Focus));
        }
    }

    /// Memakai perangkat suara sungguhan, tapi volumenya nol: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn windows_accepts_every_chime() {
        for chime in [Chime::Bell, Chime::Soft, Chime::Digital] {
            for event in [Event::Break, Event::Focus] {
                let wave = wave(chime, event, 0);
                let flags = SND_MEMORY | SND_NODEFAULT;
                assert!(unsafe { PlaySoundW(PCWSTR(wave.as_ptr().cast()), None, flags) }.as_bool());
            }
        }
    }
}
