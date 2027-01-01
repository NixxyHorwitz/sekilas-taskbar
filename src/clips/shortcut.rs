//! Shortcut dalam bentuk tulisan, misalnya "Ctrl+Alt+V".

use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Gabungan yang boleh dipakai. Ctrl atau Shift saja akan merebut shortcut bawaan semua aplikasi.
pub const HOLDS: [&str; 6] = ["Ctrl+Alt", "Ctrl+Shift", "Alt+Shift", "Ctrl+Alt+Shift", "Alt", "Win+Alt"];

pub fn keys() -> Vec<String> {
    let letters = ('A'..='Z').chain('0'..='9').map(String::from);
    letters.chain((1..=12).map(|n| format!("F{n}"))).collect()
}

/// Tombol yang ditahan dan tombol terakhirnya.
pub fn split(text: &str) -> Option<(&'static str, String)> {
    let (hold, key) = text.trim().rsplit_once('+')?;
    let hold = HOLDS.into_iter().find(|h| h.eq_ignore_ascii_case(hold.trim()))?;
    let key = key.trim().to_uppercase();
    keys().contains(&key).then_some((hold, key))
}

pub fn parse(text: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (hold, key) = split(text)?;
    let modifiers = hold.split('+').fold(MOD_NOREPEAT, |all, name| {
        all | match name {
            "Ctrl" => MOD_CONTROL,
            "Alt" => MOD_ALT,
            "Shift" => MOD_SHIFT,
            _ => MOD_WIN,
        }
    });
    let code = match key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        Some(n) => u32::from(VK_F1.0) + n - 1,
        // Kode tombol huruf dan angka sama dengan karakternya.
        None => key.bytes().next()?.into(),
    };
    Some((modifiers, code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_read_and_common_ones_refused() {
        assert_eq!(parse("Ctrl+Alt+V"), Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 0x56)));
        assert_eq!(parse(" alt+f12 "), Some((MOD_NOREPEAT | MOD_ALT, 0x7B)));
        assert_eq!(parse("Win+Alt+F"), Some((MOD_NOREPEAT | MOD_WIN | MOD_ALT, 0x46)));
        for bad in ["Ctrl+V", "Shift+A", "V", "", "Ctrl+Alt+", "Ctrl+Alt+F13", "Ctrl+Alt+Enter"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}
