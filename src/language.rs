//! Locale is local to the drawing thread. Background readers keep their event format.
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    System,
    Zh,
    En,
}

thread_local! { static ENGLISH: Cell<bool> = const { Cell::new(false) }; }

impl Language {
    fn resolves_to_english(self, lang_id: u16) -> bool {
        match self {
            // The low ten bits are the Windows primary language identifier.
            Self::System => lang_id & 0x03ff != 0x04,
            Self::Zh => false,
            Self::En => true,
        }
    }
    pub fn apply(self) {
        ENGLISH.set(self.resolves_to_english(unsafe { GetUserDefaultUILanguage() }));
    }
}

pub fn english() -> bool {
    ENGLISH.get()
}

pub fn tr<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if english() {
        en
    } else {
        zh
    }
}

#[macro_export]
macro_rules! tr_format {
    ($zh:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::language::english() {
            format!($en $(, $arg)*)
        } else {
            format!($zh $(, $arg)*)
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_language_and_manual_override() {
        for id in [0x0804, 0x0404, 0x0c04, 0x1004, 0x1404] {
            assert!(!Language::System.resolves_to_english(id));
            assert!(Language::En.resolves_to_english(id));
        }
        for id in [0x0409, 0x0809, 0x0407, 0x0411] {
            assert!(Language::System.resolves_to_english(id));
            assert!(!Language::Zh.resolves_to_english(id));
        }
    }
}
