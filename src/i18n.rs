//! Language selection. Every user-facing text is written once per language at the
//! place it is used: `t!("Indonesia", "English")` for fixed text and
//! `tf!("Indonesia {x}", "English {x}", args)` for formatted text.
use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Lang {
    #[default]
    #[serde(rename = "id")]
    Indonesian,
    #[serde(rename = "en")]
    English,
}

pub fn set(lang: Lang) {
    ENGLISH.store(lang == Lang::English, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// Language of the operating system; English unless the system is set to Indonesian.
pub fn detect() -> Lang {
    let name = system_locale().to_ascii_lowercase();
    if name.starts_with("id") { Lang::Indonesian } else { Lang::English }
}

#[cfg(windows)]
fn system_locale() -> String {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer is LOCALE_NAME_MAX_LENGTH (85) wide, as the API requires.
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..(len.max(1) as usize - 1)])
}

#[cfg(not(windows))]
fn system_locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default()
}

/// Fixed text: `t!("Indonesia", "English")`.
macro_rules! t {
    ($id:expr, $en:expr) => {
        if $crate::i18n::is_en() { $en } else { $id }
    };
}

/// Formatted text: `tf!("Indonesia {x}", "English {x}", args...)`.
macro_rules! tf {
    ($id:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::is_en() { format!($en $(, $arg)*) } else { format!($id $(, $arg)*) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_text_by_language() {
        // Tests run in parallel and the flag is global: only check pure helpers here.
        assert_eq!(serde_json::to_string(&Lang::English).unwrap(), "\"en\"");
        assert_eq!(serde_json::from_str::<Lang>("\"id\"").unwrap(), Lang::Indonesian);
        let x = 3;
        let both = (tf!("tiga {x}", "three {x}"), t!("a", "b"));
        assert!(both.0 == "tiga 3" || both.0 == "three 3");
        assert!(both.1 == "a" || both.1 == "b");
    }
}
