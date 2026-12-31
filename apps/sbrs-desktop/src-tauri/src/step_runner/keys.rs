//! Key name mapping and numeric step-parameter conversions for `step_runner`.

use seleniumbase_rs::sb_cdp::Key;

/// Maps a DOM / Recorder key name to its `sb_cdp::Key` variant, if one exists.
pub(super) fn map_cdp_key(name: &str) -> Option<Key> {
    if let Some(idx) = name
        .strip_prefix('F')
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&n| (1..=12).contains(&n))
    {
        const FKEYS: [Key; 12] = [
            Key::F1,
            Key::F2,
            Key::F3,
            Key::F4,
            Key::F5,
            Key::F6,
            Key::F7,
            Key::F8,
            Key::F9,
            Key::F10,
            Key::F11,
            Key::F12,
        ];
        return FKEYS.get(idx - 1).copied();
    }
    match name {
        "Enter" | "Return" => Some(Key::Enter),
        "Tab" => Some(Key::Tab),
        "Escape" | "Esc" => Some(Key::Escape),
        "Backspace" => Some(Key::Backspace),
        "Delete" => Some(Key::Delete),
        "ArrowUp" => Some(Key::ArrowUp),
        "ArrowDown" => Some(Key::ArrowDown),
        "ArrowLeft" => Some(Key::ArrowLeft),
        "ArrowRight" => Some(Key::ArrowRight),
        "Home" => Some(Key::Home),
        "End" => Some(Key::End),
        "PageUp" => Some(Key::PageUp),
        "PageDown" => Some(Key::PageDown),
        "Insert" => Some(Key::Insert),
        "Space" | " " => Some(Key::Space),
        "Pause" => Some(Key::Pause),
        "Shift" => Some(Key::Shift),
        "Control" => Some(Key::Control),
        "Alt" => Some(Key::Alt),
        "Meta" => Some(Key::Meta),
        _ => None,
    }
}

/// Converts a finite numeric step parameter within `[-1e9, 1e9]` into a truncated `i64`.
pub(super) fn finite_i64(value: Option<f64>) -> Option<i64> {
    let n = value?;
    if !n.is_finite() || n.abs() > 1e9 {
        return None;
    }
    let truncated = n.trunc();
    if truncated == 0.0 {
        return Some(0);
    }
    format!("{truncated:.0}").parse::<i64>().ok()
}

/// Converts a non-negative finite numeric step parameter into a `u64`.
pub(super) fn non_negative_u64(value: Option<f64>) -> Option<u64> {
    u64::try_from(finite_i64(value)?).ok()
}

/// Converts a non-negative finite numeric step parameter into a `usize`.
pub(super) fn non_negative_usize(value: Option<f64>) -> Option<usize> {
    usize::try_from(finite_i64(value)?).ok()
}
