//! Minimal two-language (English / Russian) localization.

use std::sync::atomic::{AtomicBool, Ordering};

static RU: AtomicBool = AtomicBool::new(false);

/// Picks the language: explicit `--lang`, then `AUTHLIB_PATCHER_LANG`, then the OS locale.
pub fn init(explicit: Option<&str>) {
    let lang = explicit
        .map(str::to_string)
        .or_else(|| std::env::var("AUTHLIB_PATCHER_LANG").ok())
        .or_else(sys_locale::get_locale)
        .unwrap_or_default()
        .to_ascii_lowercase();
    RU.store(["ru", "uk", "be", "kk"].iter().any(|p| lang.starts_with(p)), Ordering::Relaxed);
}

pub fn ru() -> bool {
    RU.load(Ordering::Relaxed)
}

/// `tr!(english, russian)` - selects the text for the current language.
#[macro_export]
macro_rules! tr {
    ($en:expr, $ru:expr $(,)?) => {
        if $crate::i18n::ru() { $ru } else { $en }
    };
}

/// Scans raw arguments for `--lang X` / `--lang=X` before clap builds the (localized) help.
/// Returns the language and the arguments without it (so it may appear anywhere).
pub fn take_lang_arg() -> (Option<String>, Vec<std::ffi::OsString>) {
    let mut lang = None;
    let mut rest = Vec::new();
    let mut args = std::env::args_os();
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--lang") => lang = args.next().and_then(|v| v.into_string().ok()),
            Some(s) if s.starts_with("--lang=") => lang = Some(s["--lang=".len()..].to_string()),
            _ => rest.push(a),
        }
    }
    (lang, rest)
}
