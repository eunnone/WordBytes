//! Configurable keyboard shortcuts for vocabulary status and quick lookup.

use std::collections::HashSet;

use crate::i18n::Lang;

/// A single modifier key (one side) that toggles quick lookup while
/// hovering a word, or `Off` to disable quick lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LookupShortcut {
    #[default]
    Off,
    LeftAlt,
    RightAlt,
    LeftCtrl,
    RightCtrl,
    LeftShift,
    RightShift,
}

impl LookupShortcut {
    /// Stable stored / form value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::LeftAlt => "left_alt",
            Self::RightAlt => "right_alt",
            Self::LeftCtrl => "left_ctrl",
            Self::RightCtrl => "right_ctrl",
            Self::LeftShift => "left_shift",
            Self::RightShift => "right_shift",
        }
    }

    /// Parses a stored / form value; `None` for anything unknown.
    /// An empty value means the default (off).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "off" | "none" => Some(Self::Off),
            "left_alt" | "alt" | "left alt" => Some(Self::LeftAlt),
            "right_alt" | "right alt" => Some(Self::RightAlt),
            "left_ctrl" | "left control" => Some(Self::LeftCtrl),
            "right_ctrl" | "right control" => Some(Self::RightCtrl),
            "left_shift" | "left shift" => Some(Self::LeftShift),
            "right_shift" | "right shift" => Some(Self::RightShift),
            _ => None,
        }
    }

    /// Human-readable label in the interface language.
    pub fn label(self, lang: &Lang) -> &'static str {
        match self {
            Self::Off => lang.pick("Off", "Aus"),
            Self::LeftAlt => lang.pick("Left Alt", "Linke Alt-Taste"),
            Self::RightAlt => lang.pick("Right Alt", "Rechte Alt-Taste"),
            Self::LeftCtrl => lang.pick("Left Ctrl", "Linke Strg-Taste"),
            Self::RightCtrl => lang.pick("Right Ctrl", "Rechte Strg-Taste"),
            Self::LeftShift => lang.pick("Left Shift", "Linke Umschalttaste"),
            Self::RightShift => lang.pick("Right Shift", "Rechte Umschalttaste"),
        }
    }

    pub fn is_off(self) -> bool {
        self == Self::Off
    }
}

/// One key character per status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcuts {
    pub unknown: char,
    pub learning: char,
    pub known: char,
    pub ignored: char,
    /// Opens Google Translate for the sentence under the pointer / open panel.
    pub translate: char,
    pub lookup: LookupShortcut,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            unknown: 'u',
            learning: 'l',
            known: 'k',
            ignored: 'x',
            translate: 't',
            lookup: LookupShortcut::Off,
        }
    }
}

/// Error when validating a keyboard shortcut assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutError {
    /// Not a single ASCII letter or digit character.
    Invalid,
    /// `n` and `p` are reserved for page navigation.
    Reserved,
    /// A character is assigned twice (case-insensitive).
    Duplicate,
}

impl Shortcuts {
    /// Label of the configured quick-lookup key.
    pub fn lookup_label(self, lang: &Lang) -> &'static str {
        self.lookup.label(lang)
    }

    /// Validates uniqueness and reserved keys.
    pub fn validate(self) -> Result<(), ShortcutError> {
        let keys = [
            self.unknown,
            self.learning,
            self.known,
            self.ignored,
            self.translate,
        ];
        let mut seen = HashSet::new();
        for key in keys {
            if !key.is_ascii_alphanumeric() {
                return Err(ShortcutError::Invalid);
            }
            if matches!(key.to_ascii_lowercase(), 'n' | 'p') {
                return Err(ShortcutError::Reserved);
            }
            if !seen.insert(key.to_ascii_lowercase()) {
                return Err(ShortcutError::Duplicate);
            }
        }
        Ok(())
    }

    /// Builds the assignment from four status keys, a sentence-translation
    /// key, and the quick-lookup modifier.
    pub fn from_form_with_translate_and_lookup(
        unknown: &str,
        learning: &str,
        known: &str,
        ignored: &str,
        translate: &str,
        lookup: &str,
    ) -> Result<Self, ShortcutError> {
        let mut shortcuts =
            Self::from_form_with_translate(unknown, learning, known, ignored, translate)?;
        let lookup = LookupShortcut::parse(lookup).ok_or(ShortcutError::Invalid)?;
        shortcuts.lookup = lookup;
        Ok(shortcuts)
    }

    /// Builds the assignment from four status keys plus the translation key.
    pub fn from_form_with_translate(
        unknown: &str,
        learning: &str,
        known: &str,
        ignored: &str,
        translate: &str,
    ) -> Result<Self, ShortcutError> {
        let parse = |value: &str| -> Result<char, ShortcutError> {
            let mut chars = value.trim().chars();
            let character = chars.next().ok_or(ShortcutError::Invalid)?;
            if chars.next().is_some() || !character.is_ascii_alphanumeric() {
                return Err(ShortcutError::Invalid);
            }
            Ok(character.to_ascii_lowercase())
        };
        let shortcuts = Self {
            unknown: parse(unknown)?,
            learning: parse(learning)?,
            known: parse(known)?,
            ignored: parse(ignored)?,
            translate: parse(translate)?,
            lookup: LookupShortcut::Off,
        };
        shortcuts.validate()?;
        Ok(shortcuts)
    }

    /// Builds the assignment from four form values plus the quick-lookup
    /// modifier, using the default translation key (`t`).
    pub fn from_form_with_lookup(
        unknown: &str,
        learning: &str,
        known: &str,
        ignored: &str,
        lookup: &str,
    ) -> Result<Self, ShortcutError> {
        let lookup = LookupShortcut::parse(lookup).ok_or(ShortcutError::Invalid)?;
        let mut shortcuts = Self::from_form(unknown, learning, known, ignored)?;
        shortcuts.lookup = lookup;
        Ok(shortcuts)
    }

    /// Builds the assignment from four form values, keeping the defaults for
    /// translation (`t`) and quick lookup (off).
    pub fn from_form(
        unknown: &str,
        learning: &str,
        known: &str,
        ignored: &str,
    ) -> Result<Self, ShortcutError> {
        Self::from_form_with_translate(unknown, learning, known, ignored, "t")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_u_l_k_x() {
        let shortcuts = Shortcuts::default();
        assert_eq!(shortcuts.unknown, 'u');
        assert_eq!(shortcuts.learning, 'l');
        assert_eq!(shortcuts.known, 'k');
        assert_eq!(shortcuts.ignored, 'x');
        assert_eq!(shortcuts.translate, 't');
    }

    #[test]
    fn validation_rejects_reserved_and_duplicates() {
        let reserved_n = Shortcuts {
            known: 'n',
            ..Shortcuts::default()
        };
        assert_eq!(reserved_n.validate(), Err(ShortcutError::Reserved));
        let reserved_p = Shortcuts {
            known: 'p',
            ..Shortcuts::default()
        };
        assert_eq!(reserved_p.validate(), Err(ShortcutError::Reserved));
        let duplicate = Shortcuts {
            known: 'l',
            ..Shortcuts::default()
        };
        assert_eq!(duplicate.validate(), Err(ShortcutError::Duplicate));
        let invalid = Shortcuts {
            known: ' ',
            ..Shortcuts::default()
        };
        assert_eq!(invalid.validate(), Err(ShortcutError::Invalid));
    }

    #[test]
    fn lookup_defaults_to_off_and_parses_variants() {
        assert_eq!(Shortcuts::default().lookup, LookupShortcut::Off);
        assert_eq!(
            LookupShortcut::parse("right_ctrl"),
            Some(LookupShortcut::RightCtrl)
        );
        assert_eq!(LookupShortcut::parse(" OFF "), Some(LookupShortcut::Off));
        assert_eq!(LookupShortcut::parse(""), Some(LookupShortcut::Off));
        assert_eq!(
            LookupShortcut::parse("left_alt"),
            Some(LookupShortcut::LeftAlt)
        );
        assert_eq!(LookupShortcut::parse("alt+f4"), None);
        let parsed = Shortcuts::from_form_with_lookup("u", "l", "k", "x", "left_shift").unwrap();
        assert_eq!(parsed.lookup, LookupShortcut::LeftShift);
        assert_eq!(
            Shortcuts::from_form_with_lookup("u", "l", "k", "x", "bogus"),
            Err(ShortcutError::Invalid)
        );
    }

    #[test]
    fn form_parses_case_insensitive_single_keys() {
        let shortcuts = Shortcuts::from_form(" U ", "l", "K", "i").unwrap();
        assert_eq!(
            (
                shortcuts.unknown,
                shortcuts.learning,
                shortcuts.known,
                shortcuts.ignored,
                shortcuts.translate
            ),
            ('u', 'l', 'k', 'i', 't')
        );
        let custom = Shortcuts::from_form_with_translate("u", "l", "k", "x", "T").unwrap();
        assert_eq!(custom.translate, 't');
        assert_eq!(
            Shortcuts::from_form_with_translate("u", "l", "k", "x", "u"),
            Err(ShortcutError::Duplicate)
        );
        assert_eq!(
            Shortcuts::from_form("1", "2", "3", "33"),
            Err(ShortcutError::Invalid)
        );
        assert_eq!(
            Shortcuts::from_form("1", "2", "3", "1"),
            Err(ShortcutError::Duplicate)
        );
    }
}
