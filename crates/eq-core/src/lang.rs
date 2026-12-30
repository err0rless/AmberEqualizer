//! The language of all texts. Both versions stand side by side where they are used, so
//! that neither is forgotten when one changes.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    Korean,
    English,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::Korean, Self::English];

    /// In the language itself, for people who cannot read the present one.
    pub fn name(self) -> &'static str {
        match self {
            Self::Korean => "한국어",
            Self::English => "English",
        }
    }
}

static SHARED: AtomicU8 = AtomicU8::new(Language::Korean as u8);

thread_local! {
    /// Tests run at the same time in one process.
    static OWN: Cell<Option<Language>> = const { Cell::new(None) };
}

/// For all threads that have none of their own.
pub fn set_language(language: Language) {
    set_own_language(language);
    SHARED.store(language as u8, Ordering::Relaxed);
}

/// Only for this thread.
pub fn set_own_language(language: Language) {
    OWN.set(Some(language));
}

pub fn language() -> Language {
    OWN.get().unwrap_or_else(|| {
        let shared = SHARED.load(Ordering::Relaxed);
        let mut all = Language::ALL.into_iter();
        all.find(|l| *l as u8 == shared).unwrap_or_default()
    })
}

/// The version of a text in the present language.
pub fn tr<T>(korean: T, english: T) -> T {
    match language() {
        Language::Korean => korean,
        Language::English => english,
    }
}

/// `format!` with the version in the present language. Both get all arguments.
#[macro_export]
macro_rules! tr {
    ($korean:literal, $english:literal $(, $argument:expr)* $(,)?) => {
        match $crate::language() {
            $crate::Language::Korean => format!($korean $(, $argument)*),
            $crate::Language::English => format!($english $(, $argument)*),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_keeps_the_language_that_it_has_set() {
        let count = 3;
        set_own_language(Language::English);
        std::thread::spawn(|| set_own_language(Language::Korean))
            .join()
            .unwrap();
        assert_eq!(tr("소리", "Sound"), "Sound");
        assert_eq!(tr!("{count}개, {}", "{} of {count}", 1), "1 of 3");
        set_own_language(Language::Korean);
        assert_eq!(tr("소리", "Sound"), "소리");
        assert_eq!(tr!("{count}개, {}", "{} of {count}", 1), "3개, 1");
    }
}
