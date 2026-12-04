//! The UI language on the Rust side (tray menu, notifications). It follows the same Language
//! setting as the webview: System (the OS language, English when it is neither German nor
//! English), Deutsch or English. Ported in spirit from Lymic's `app/locale.rs`.

use crate::preferences::Language;
use serde::Serialize;
use std::sync::{Arc, Mutex};

/// A language the app has texts for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Locale {
    #[default]
    En,
    De,
}

impl Locale {
    /// Maps a language tag such as `de-AT`, `de_DE.UTF-8` or `en-US`; English when none fits.
    pub fn from_tag(tag: &str) -> Self {
        let language = tag
            .split(['-', '_', '.'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match language.as_str() {
            "de" => Self::De,
            _ => Self::En,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn maps_language_tags() {
        assert_eq!(Locale::from_tag("de-AT"), Locale::De);
        assert_eq!(Locale::from_tag("de_DE.UTF-8"), Locale::De);
        assert_eq!(Locale::from_tag("DE"), Locale::De);
        assert_eq!(Locale::from_tag("en-US"), Locale::En);
        assert_eq!(Locale::from_tag("fr-FR"), Locale::En);
        assert_eq!(Locale::from_tag(""), Locale::En);
    }

    #[test]
    fn resolves_the_setting() {
        assert_eq!(resolve(Language::De, Some("en-US")), Locale::De);
        assert_eq!(resolve(Language::En, Some("de-DE")), Locale::En);
        assert_eq!(resolve(Language::System, Some("de-CH")), Locale::De);
        assert_eq!(resolve(Language::System, Some("it-IT")), Locale::En);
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
