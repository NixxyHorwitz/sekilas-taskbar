//! Lirik bertanda waktu dari LRCLIB (gratis, tanpa akun). Yang dikirim hanya judul, penyanyi,
//! album, dan panjang lagu. Hasilnya cukup diingat selama Sekilas menyala.

use crate::http;
use serde_json::Value;
use std::time::Duration;

const HOST: &str = "lrclib.net";
/// Hasil pencarian berisi lirik banyak lagu sekaligus.
const MAX_ANSWER: usize = 2 * 1024 * 1024;
/// Selisih panjang yang masih dianggap rekaman yang sama.
const SAME_LENGTH: f64 = 4.0;
/// Jeda nyanyian yang lebih pendek dari ini tidak perlu ditandai.
const BREAK: Duration = Duration::from_secs(5);
/// Barisnya diganti sedikit lebih awal, karena menggambar juga butuh waktu.
const LEAD: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: Duration,
    /// Kosong berarti tidak ada yang dinyanyikan.
    pub text: String,
}

/// Semua baris, dari yang paling awal. Tidak pernah kosong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lyrics(pub Vec<Line>);

impl Lyrics {
    fn parse(text: &str) -> Option<Self> {
        let mut lines = Vec::new();
        for line in text.lines() {
            let (mut rest, mut times) = (line.trim(), Vec::new());
            // Satu baris bisa dinyanyikan beberapa kali: "[00:10.00][01:10.00]teks".
            while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
                let Some(time) = time(tag) else { break };
                times.push(time);
                rest = after.trim_start();
            }
            let text = without_marks(rest);
            lines.extend(times.into_iter().map(|at| Line { at, text: text.clone() }));
        }
        lines.sort_by_key(|l| l.at);
        // Jeda pendek dilewati, jadi baris sebelumnya tetap tampil.
        let next: Vec<_> = lines.iter().skip(1).map(|l| l.at).chain([Duration::MAX]).collect();
        let mut next = next.into_iter();
        lines.retain(|l| {
            let until = next.next().unwrap_or(Duration::MAX);
            !l.text.is_empty() || until - l.at >= BREAK
        });
        lines.iter().any(|l| !l.text.is_empty()).then_some(Self(lines))
    }

    /// Baris yang sedang dinyanyikan. `None` sebelum baris pertama.
    pub fn index(&self, position: Duration) -> Option<usize> {
        self.0.partition_point(|l| l.at <= position + LEAD).checked_sub(1)
    }

    /// Baris yang sedang dinyanyikan, kalau sedang ada.
    pub fn now(&self, position: Duration) -> Option<&str> {
        self.index(position).map(|i| self.0[i].text.as_str()).filter(|t| !t.is_empty())
    }

    /// Baris bernyanyi berikutnya.
    pub fn coming(&self, position: Duration) -> Option<&str> {
        let from = self.index(position).map_or(0, |i| i + 1);
        self.0[from..].iter().map(|l| l.text.as_str()).find(|t| !t.is_empty())
    }

    /// Berapa lama lagi sampai barisnya berganti.
    pub fn until_next(&self, position: Duration) -> Option<Duration> {
        let next = self.0.get(self.index(position).map_or(0, |i| i + 1))?;
        Some(next.at.saturating_sub(position + LEAD))
    }

    /// Contoh untuk pratinjau di jendela pengaturan.
    pub fn example() -> Self {
        let line = |at, text: &str| Line { at: Duration::from_secs(at), text: text.into() };
        Self(vec![line(0, "Baris yang sedang dinyanyikan"), line(600, "Baris berikutnya")])
    }
}

/// "03:25.40" ke lamanya.
fn time(tag: &str) -> Option<Duration> {
    let (minutes, seconds) = tag.split_once(':')?;
    let seconds: f64 = seconds.replace(':', ".").parse().ok()?;
    (seconds.is_finite() && (0.0..60.0).contains(&seconds))
        .then_some(())
        .and(minutes.parse::<u32>().ok())
        .filter(|m| *m < 600)
        .map(|m| Duration::from_secs_f64(f64::from(m) * 60.0 + seconds))
}

/// Membuang tanda waktu per kata: "<00:12.00> halo".
fn without_marks(text: &str) -> String {
    let mut clean = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        clean.push_str(before);
        match after.split_once('>').filter(|(tag, _)| time(tag).is_some()) {
            Some((_, after)) => rest = after,
            None => {
                clean.push('<');
                rest = after;
            }
        }
    }
    clean.push_str(rest);
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lagu yang dicari.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub seconds: Option<u64>,
}

/// `Ok(None)` berarti liriknya memang tidak ada. Memblokir, jadi harus lewat antrean internet.
pub fn fetch(song: &Song) -> Result<Option<Lyrics>, ()> {
    let mut path = format!("/api/get?track_name={}&artist_name={}", http::encode(&song.title), http::encode(&song.artist));
    if !song.album.is_empty() {
        path += &format!("&album_name={}", http::encode(&song.album));
    }
    if let Some(seconds) = song.seconds {
        path += &format!("&duration={seconds}");
    }
    match http::download(HOST, &path, MAX_ANSWER, |_| {}) {
        Ok(body) => {
            let answer: Value = serde_json::from_slice(&body).map_err(drop)?;
            if let Some(found) = answer["syncedLyrics"].as_str().and_then(Lyrics::parse) {
                return Ok(Some(found));
            }
            if answer["instrumental"] == true {
                return Ok(None);
            }
        }
        Err(error) if http::is_missing(&error) => {}
        Err(_) => return Err(()),
    }
    // Judulnya sering berbeda sedikit: "(Remastered)", "(feat. …)", atau nama albumnya.
    let (title, artist) = simple(&song.title, &song.artist);
    let path = format!("/api/search?track_name={}&artist_name={}", http::encode(&title), http::encode(&artist));
    let body = http::download(HOST, &path, MAX_ANSWER, |_| {}).map_err(drop)?;
    Ok(choose(&serde_json::from_slice(&body).map_err(drop)?, song.seconds))
}

/// Rekaman yang panjangnya paling mirip dan liriknya bertanda waktu.
fn choose(answer: &Value, seconds: Option<u64>) -> Option<Lyrics> {
    let gap = |song: &Value| match (seconds, song["duration"].as_f64()) {
        (Some(wanted), Some(length)) => (length - wanted as f64).abs(),
        _ => 0.0,
    };
    let mut songs: Vec<_> = answer.as_array()?.iter().filter(|s| s["syncedLyrics"].is_string() && gap(s) <= SAME_LENGTH).collect();
    songs.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
    songs.into_iter().find_map(|s| Lyrics::parse(s["syncedLyrics"].as_str()?))
}

/// Judul dan penyanyi tanpa tambahan, untuk pencarian yang lebih longgar.
fn simple(title: &str, artist: &str) -> (String, String) {
    let mut clean = String::new();
    let mut depth = 0;
    for c in title.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 => clean.push(c),
            _ => {}
        }
    }
    let clean = if clean.trim().is_empty() { title } else { &clean };
    let mut title = clean.trim();
    let mut artist = artist.trim_end_matches(" - Topic").trim();
    if let Some((first, second)) = title.split_once(" - ") {
        let lower = second.to_lowercase();
        if ["remaster", "live", "single", "version", "edit", "mono", "stereo", "acoustic"].iter().any(|w| lower.contains(w)) {
            title = first;
        } else {
            // Judul video biasanya "Penyanyi - Lagu".
            (artist, title) = (first, second);
        }
    }
    let title = title.split(" feat").next().unwrap_or(title);
    let artist = artist.split([',', ';', '&']).next().unwrap_or(artist).split(" feat").next().unwrap_or(artist);
    (title.trim().into(), artist.trim().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[ar:Contoh]\n[00:10.50]Satu\n[00:14.00]\n[00:16.00][01:00.00]Dua <00:17.00> kata\n[00:20.00]\n[00:30.25]Tiga < empat\nrusak\n[99:99.00]x";

    #[test]
    fn reads_time_tags() {
        let lyrics = Lyrics::parse(TEXT).unwrap();
        let lines: Vec<_> = lyrics.0.iter().map(|l| (l.at.as_millis(), l.text.as_str())).collect();
        // Jeda dua detik dilewati, yang sepuluh detik tetap ada.
        assert_eq!(lines, [(10_500, "Satu"), (16_000, "Dua kata"), (20_000, ""), (30_250, "Tiga < empat"), (60_000, "Dua kata")]);
        for empty in ["", "tanpa waktu", "[00:01.00]", "[00:01.00]\n[00:09.00] "] {
            assert_eq!(Lyrics::parse(empty), None, "{empty}");
        }
    }

    #[test]
    fn follows_the_song() {
        let lyrics = Lyrics::parse(TEXT).unwrap();
        let at = |ms| Duration::from_millis(ms);
        assert_eq!((lyrics.now(at(0)), lyrics.coming(at(0))), (None, Some("Satu")));
        assert_eq!((lyrics.now(at(10_400)), lyrics.coming(at(10_400))), (Some("Satu"), Some("Dua kata")));
        assert_eq!((lyrics.now(at(25_000)), lyrics.coming(at(25_000))), (None, Some("Tiga < empat")));
        assert_eq!((lyrics.now(at(90_000)), lyrics.coming(at(90_000))), (Some("Dua kata"), None));
        assert_eq!(lyrics.until_next(at(0)), Some(at(10_350)));
        assert_eq!((lyrics.until_next(at(15_900)), lyrics.until_next(at(90_000))), (Some(at(4_000 - 50)), None));
    }

    #[test]
    fn picks_the_recording_of_the_same_length() {
        let song = |length: f64, text: &str| serde_json::json!({"duration": length, "syncedLyrics": text});
        let answer = serde_json::json!([song(300.0, "[00:01.00]panjang"), {"duration": 200.0, "syncedLyrics": null}, song(203.0, "[00:01.00]agak"), song(201.0, "[00:01.00]pas")]);
        let text = |seconds| choose(&answer, seconds).map(|l| l.0[0].text.clone());
        assert_eq!([text(Some(200)), text(Some(150)), text(None)], [Some("pas".into()), None, Some("panjang".into())]);
        assert_eq!(choose(&serde_json::json!({}), None), None);
    }

    #[test]
    fn titles_lose_their_extras() {
        let text = |title, artist| {
            let (t, a) = simple(title, artist);
            format!("{a}/{t}")
        };
        assert_eq!(text("Hey Jude - Remastered 2015", "The Beatles"), "The Beatles/Hey Jude");
        assert_eq!(text("Lagu (feat. Budi) [Live]", "Ani, Budi"), "Ani/Lagu");
        assert_eq!(text("Hindia - Evaluasi (Official Music Video)", "Sun Eater"), "Hindia/Evaluasi");
        assert_eq!(text("(Tanpa Nama)", "Ani - Topic"), "Ani/(Tanpa Nama)");
    }

    /// Butuh internet: `cargo test fetches_live_lyrics -- --ignored`.
    #[test]
    #[ignore]
    fn fetches_live_lyrics() {
        let song = |title: &str, artist: &str, seconds| Song { title: title.into(), artist: artist.into(), album: String::new(), seconds };
        let found = fetch(&song("Evaluasi", "Hindia", Some(194))).unwrap().unwrap();
        assert!(found.0.len() > 20 && found.0.last().unwrap().at < Duration::from_secs(194));
        assert!(fetch(&song("Hindia - Evaluasi (Official Music Video)", "Sun Eater", Some(195))).unwrap().is_some());
        assert_eq!(fetch(&song("zzqqxxyy", "zzqqxxyy", None)), Ok(None));
    }
}
