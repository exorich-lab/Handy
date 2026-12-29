//! Lightweight macOS-locale-aware UI localization (Russian & English).

use crate::macos_glass;
use crate::settings::UiLanguage;
use once_cell::sync::Lazy;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLang {
    En,
    Ru,
}

static SYSTEM_LANG: Lazy<UiLang> = Lazy::new(|| {
    let raw = macos_glass::system_preferred_language()
        .or_else(|| std::env::var("LC_ALL").ok())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if raw.starts_with("ru") {
        UiLang::Ru
    } else {
        UiLang::En
    }
});

pub fn resolve_lang(pref: UiLanguage) -> UiLang {
    match pref {
        UiLanguage::Auto => *SYSTEM_LANG,
        UiLanguage::Ru => UiLang::Ru,
        UiLanguage::En => UiLang::En,
    }
}

#[inline]
pub fn t(lang: UiLang, en: &'static str, ru: &'static str) -> &'static str {
    match lang {
        UiLang::En => en,
        UiLang::Ru => ru,
    }
}
