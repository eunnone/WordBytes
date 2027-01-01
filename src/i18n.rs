//! Language selection for the interface.
//!
//! The application is deliberately small: instead of a translation catalog,
//! each call site uses [`Lang::pick`] to choose between an English and a
//! German text. This keeps the text visible right where it is used.

/// Supported interface languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    /// English is the default and fallback language.
    #[default]
    En,
    /// German.
    De,
}

impl Lang {
    /// Language code for `lang="…"` and the database.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::De => "de",
        }
    }

    /// Reads a stored language code; unknown values yield `None`.
    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "en" => Some(Lang::En),
            "de" => Some(Lang::De),
            _ => None,
        }
    }

    /// `true` if German is selected.
    pub fn is_de(self) -> bool {
        self == Lang::De
    }

    /// Chooses between English and German text.
    pub fn pick(self, english: &'static str, german: &'static str) -> &'static str {
        match self {
            Lang::En => english,
            Lang::De => german,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_the_default_and_roundtrips() {
        assert_eq!(Lang::default(), Lang::En);
        for lang in [Lang::En, Lang::De] {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code(" DE "), Some(Lang::De));
        assert_eq!(Lang::from_code("fr"), None);
    }

    #[test]
    fn pick_and_is_de() {
        assert_eq!(Lang::En.pick("Library", "Bibliothek"), "Library");
        assert_eq!(Lang::De.pick("Library", "Bibliothek"), "Bibliothek");
        assert!(Lang::De.is_de());
        assert!(!Lang::En.is_de());
    }
}
