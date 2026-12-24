//! The UI language on the Rust side (tray menu, notifications). It follows the same Language
//! setting as the webview: System (the OS language, English when the app has no texts in it) or one
//! of the languages below. Ported in spirit from Lymic's `app/locale.rs`.

use crate::preferences::Language;
use std::sync::{Arc, Mutex};

/// A language the app has texts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    #[default]
    En,
    De,
    Es,
    Fr,
    It,
    Nl,
    Pl,
    PtBr,
    ZhHans,
    Ja,
}

impl Locale {
    /// Maps a language tag such as `de-AT`, `de_DE.UTF-8` or `en-US`; English when none fits. The
    /// same rules as `resolveLocale` in the frontend; `language-tags.json` tests both.
    pub fn from_tag(tag: &str) -> Self {
        let tag = tag
            .split(['.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let mut subtags = tag.split(['-', '_']);
        match subtags.next().unwrap_or_default() {
            "de" => Self::De,
            "es" => Self::Es,
            "fr" => Self::Fr,
            "it" => Self::It,
            "nl" => Self::Nl,
            "pl" => Self::Pl,
            "pt" => Self::PtBr,
            "ja" => Self::Ja,
            "zh" => {
                let subtags: Vec<&str> = subtags.collect();
                let traditional = ["hant", "tw", "hk", "mo"];
                // Traditional Chinese has no translation. A script in the tag counts more than
                // the region.
                if subtags.contains(&"hans") || !subtags.iter().any(|s| traditional.contains(s)) {
                    Self::ZhHans
                } else {
                    Self::En
                }
            }
            _ => Self::En,
        }
    }
}

/// The language the setting stands for on this machine (`system` = the OS language).
pub fn for_setting(language: Language) -> Locale {
    resolve(language, sys_locale::get_locale().as_deref())
}

/// The language the setting stands for; `system` is the OS language given as `system_tag`.
pub fn resolve(language: Language, system_tag: Option<&str>) -> Locale {
    match language {
        Language::De => Locale::De,
        Language::En => Locale::En,
        Language::Es => Locale::Es,
        Language::Fr => Locale::Fr,
        Language::It => Locale::It,
        Language::Nl => Locale::Nl,
        Language::Pl => Locale::Pl,
        Language::PtBr => Locale::PtBr,
        Language::ZhHans => Locale::ZhHans,
        Language::Ja => Locale::Ja,
        Language::System => system_tag.map(Locale::from_tag).unwrap_or_default(),
    }
}

/// Called with the new locale on every change.
pub type LocaleListener = Arc<dyn Fn(Locale) + Send + Sync>;

/// The current Rust-side locale (Tauri state). The tray subscribes to changes.
#[derive(Clone, Default)]
pub struct CurrentLocale {
    inner: Arc<Mutex<Inner>>,
}

#[derive(Default)]
struct Inner {
    locale: Locale,
    listeners: Vec<LocaleListener>,
}

impl CurrentLocale {
    pub fn new(locale: Locale) -> Self {
        let current = Self::default();
        current.lock().locale = locale;
        current
    }

    pub fn get(&self) -> Locale {
        self.lock().locale
    }

    /// Sets the locale; tells every listener when it changed.
    pub fn set(&self, locale: Locale) {
        let listeners = {
            let mut inner = self.lock();
            if inner.locale == locale {
                return;
            }
            inner.locale = locale;
            inner.listeners.clone()
        };
        for listener in listeners {
            listener(locale);
        }
    }

    pub fn subscribe(&self, listener: LocaleListener) {
        self.lock().listeners.push(listener);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn maps_language_tags() {
        // The list the frontend is tested with, too.
        let tags: HashMap<String, Language> =
            serde_json::from_str(include_str!("../../src/lib/i18n/language-tags.json")).unwrap();
        assert!(tags.len() > 40);
        for (tag, language) in tags {
            assert_eq!(Locale::from_tag(&tag), resolve(language, None), "{tag}");
        }
    }

    #[test]
    fn resolves_the_setting() {
        assert_eq!(resolve(Language::De, Some("en-US")), Locale::De);
        assert_eq!(resolve(Language::En, Some("de-DE")), Locale::En);
        assert_eq!(resolve(Language::System, Some("de-CH")), Locale::De);
        assert_eq!(resolve(Language::System, Some("pt-PT")), Locale::PtBr);
        assert_eq!(resolve(Language::System, Some("sv-SE")), Locale::En);
        assert_eq!(resolve(Language::System, None), Locale::En);
    }

    #[test]
    fn tells_listeners_only_about_changes() {
        let current = CurrentLocale::new(Locale::En);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        current.subscribe(Arc::new(move |locale| {
            assert_eq!(locale, Locale::De);
            seen.fetch_add(1, Ordering::SeqCst);
        }));
        current.set(Locale::En);
        current.set(Locale::De);
        current.set(Locale::De);
        assert_eq!(current.get(), Locale::De);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
