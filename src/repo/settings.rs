//! Persistent application settings in the `settings` table.

use crate::db::Result;
use rusqlite::{params, OptionalExtension};

use crate::i18n::Lang;
use crate::shortcuts::{LookupShortcut, ShortcutError, Shortcuts};

/// Key of the UI language.
const LANGUAGE_KEY: &str = "language";
const SHORTCUT_UNKNOWN: &str = "shortcut_unknown";
const SHORTCUT_LEARNING: &str = "shortcut_learning";
const SHORTCUT_KNOWN: &str = "shortcut_known";
const SHORTCUT_IGNORED: &str = "shortcut_ignored";
const SHORTCUT_TRANSLATE: &str = "shortcut_translate";
const SHORTCUT_LOOKUP: &str = "shortcut_lookup";
const LIKELY_NAMES_BACKFILL: &str = "stats_likely_names_backfill";
const LIBRARY_SORT: &str = "library_sort";
const LIBRARY_DIR: &str = "library_dir";
const READER_HOVER_MEANING: &str = "reader_hover_meaning";
const READER_STRETCH_MULTIPLIER: &str = "reader_stretch_multiplier";
const DICTIONARY_TEMPLATE: &str = "dictionary_template";
const DICTIONARY_TEMPLATES: &str = "dictionary_templates";

/// Multiplier for the violet "next words" reader underline when the setting
/// has never been changed or holds an unusable value (in tenths: 20 = 2).
pub const DEFAULT_STRETCH_MULTIPLIER_TENTHS: u32 = 20;
/// Upper bound accepted for the multiplier (in tenths: 100 = 10); 0 turns
/// the underlining off.
pub const MAX_STRETCH_MULTIPLIER_TENTHS: u32 = 100;

fn read_value(conn: &rusqlite::Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()?)
}

fn write_value(conn: &rusqlite::Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn read_meta(conn: &rusqlite::Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = ?1",
            [key],
            |row| row.get(0),
        )
        .optional()?)
}

fn write_meta(conn: &rusqlite::Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Reads the stored language; a missing or unknown value
/// means English.
/// Repository for the settings table. The free functions below hold the
/// queries; this struct is the uniform entry point used by callers.
pub struct SettingsRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> SettingsRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }

    pub fn get_language(&self) -> Result<Lang> {
        get_language(self.conn)
    }
    pub fn set_language(&self, lang: Lang) -> Result<()> {
        set_language(self.conn, lang)
    }
    pub fn get_shortcuts(&self) -> Result<Shortcuts> {
        get_shortcuts(self.conn)
    }
    pub fn set_shortcuts(&self, shortcuts: Shortcuts) -> Result<()> {
        set_shortcuts(self.conn, shortcuts)
    }
    pub fn likely_names_backfill_pending(&self) -> Result<bool> {
        likely_names_backfill_pending(self.conn)
    }
    pub fn clear_likely_names_backfill(&self) -> Result<()> {
        clear_likely_names_backfill(self.conn)
    }
    pub fn get_value(&self, key: &str) -> Result<Option<String>> {
        get_value(self.conn, key)
    }
    pub fn set_value(&self, key: &str, value: &str) -> Result<()> {
        set_value(self.conn, key, value)
    }
    pub fn get_reader_hover_meaning(&self) -> Result<bool> {
        get_reader_hover_meaning(self.conn)
    }
    pub fn set_reader_hover_meaning(&self, enabled: bool) -> Result<()> {
        set_reader_hover_meaning(self.conn, enabled)
    }
    pub fn get_reader_stretch_multiplier_tenths(&self) -> Result<u32> {
        get_reader_stretch_multiplier_tenths(self.conn)
    }
    pub fn set_reader_stretch_multiplier_tenths(&self, tenths: u32) -> Result<()> {
        set_reader_stretch_multiplier_tenths(self.conn, tenths)
    }
    pub fn get_dictionary_settings(&self) -> Result<crate::services::dictionary::DictionarySettings> {
        get_dictionary_settings(self.conn)
    }
    pub fn set_dictionary_settings(
        &self,
        settings: &crate::services::dictionary::DictionarySettings,
    ) -> Result<()> {
        set_dictionary_settings(self.conn, settings)
    }
    pub fn get_dictionary_template(&self) -> Result<String> {
        get_dictionary_template(self.conn)
    }
    pub fn set_dictionary_template(&self, template: &str) -> Result<()> {
        set_dictionary_template(self.conn, template)
    }
    pub fn get_library_sort(&self) -> Result<Option<String>> {
        get_library_sort(self.conn)
    }
    pub fn get_library_dir(&self) -> Result<Option<String>> {
        get_library_dir(self.conn)
    }
    pub fn set_library_sort(&self, sort: &str, dir: &str) -> Result<()> {
        set_library_sort(self.conn, sort, dir)
    }
}

/// Reads an internal application metadata value by key.
pub fn get_value(conn: &rusqlite::Connection, key: &str) -> Result<Option<String>> {
    read_meta(conn, key)
}

/// Writes an internal application metadata value by key.
pub fn set_value(conn: &rusqlite::Connection, key: &str, value: &str) -> Result<()> {
    write_meta(conn, key, value)
}

pub fn get_language(conn: &rusqlite::Connection) -> Result<Lang> {
    Ok(read_value(conn, LANGUAGE_KEY)?
        .as_deref()
        .and_then(Lang::from_code)
        .unwrap_or_default())
}

/// Stores the UI language.
pub fn set_language(conn: &rusqlite::Connection, lang: Lang) -> Result<()> {
    write_value(conn, LANGUAGE_KEY, lang.code())
}

/// Reads the status shortcuts. An invalid stored assignment
/// (duplicate, reserved, empty) falls back entirely to the defaults
/// so the UI never ends up in an unusable state.
pub fn get_shortcuts(conn: &rusqlite::Connection) -> Result<Shortcuts> {
    let defaults = Shortcuts::default();
    let read_char = |key: &str, fallback: char| -> Result<char> {
        Ok(read_value(conn, key)?
            .and_then(|value| value.trim().chars().next())
            .unwrap_or(fallback))
    };
    let lookup = read_value(conn, SHORTCUT_LOOKUP)?
        .as_deref()
        .and_then(LookupShortcut::parse)
        .unwrap_or(defaults.lookup);
    let shortcuts = Shortcuts {
        unknown: read_char(SHORTCUT_UNKNOWN, defaults.unknown)?,
        learning: read_char(SHORTCUT_LEARNING, defaults.learning)?,
        known: read_char(SHORTCUT_KNOWN, defaults.known)?,
        ignored: read_char(SHORTCUT_IGNORED, defaults.ignored)?,
        translate: read_char(SHORTCUT_TRANSLATE, defaults.translate)?,
        lookup,
    };
    Ok(if shortcuts.validate().is_ok() {
        shortcuts
    } else {
        defaults
    })
}

/// True when the one-time likely-name stats backfill has not run yet.
pub fn likely_names_backfill_pending(conn: &rusqlite::Connection) -> Result<bool> {
    Ok(read_meta(conn, LIKELY_NAMES_BACKFILL)?.as_deref() == Some("1"))
}

/// Whether reader words show their meaning in the plain-hover tooltip.
/// On by default: only an explicit stored `0` turns it off, so existing
/// databases without the key keep the previous behaviour.
pub fn get_reader_hover_meaning(conn: &rusqlite::Connection) -> Result<bool> {
    Ok(read_value(conn, READER_HOVER_MEANING)?.as_deref() != Some("0"))
}

/// Stores the plain-hover meaning toggle (`1` shown, `0` hidden).
pub fn set_reader_hover_meaning(conn: &rusqlite::Connection, enabled: bool) -> Result<()> {
    write_value(conn, READER_HOVER_MEANING, if enabled { "1" } else { "0" })
}

/// Parses a multiplier with at most one decimal digit ("2", "1.5", "0.5")
/// into tenths. Rejects empty, negative, >10 and multi-decimal values.
pub fn parse_stretch_multiplier(raw: &str) -> Option<u32> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (whole, fraction) = match raw.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (raw, None),
    };
    if whole.is_empty() || !whole.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let whole: u32 = whole.parse().ok()?;
    let fraction_digit = match fraction {
        None => 0,
        Some(fraction) => {
            if fraction.len() != 1 || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            fraction.parse::<u32>().ok()?
        }
    };
    let tenths = whole.checked_mul(10)?.checked_add(fraction_digit)?;
    (tenths <= MAX_STRETCH_MULTIPLIER_TENTHS).then_some(tenths)
}

/// Formats tenths back to the shortest accepted input ("2", "1.5").
pub fn format_stretch_multiplier(tenths: u32) -> String {
    if tenths % 10 == 0 {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// Reads the multiplier for the violet next-words reader underline in tenths.
/// Missing, non-numeric, multi-decimal or out-of-range values fall back to
/// the default (2 = 20 tenths).
pub fn get_reader_stretch_multiplier_tenths(conn: &rusqlite::Connection) -> Result<u32> {
    Ok(read_value(conn, READER_STRETCH_MULTIPLIER)?
        .as_deref()
        .and_then(parse_stretch_multiplier)
        .unwrap_or(DEFAULT_STRETCH_MULTIPLIER_TENTHS))
}

/// Stores the violet next-words multiplier (in tenths), clamped to the range.
pub fn set_reader_stretch_multiplier_tenths(
    conn: &rusqlite::Connection,
    tenths: u32,
) -> Result<()> {
    let tenths = tenths.min(MAX_STRETCH_MULTIPLIER_TENTHS);
    write_value(
        conn,
        READER_STRETCH_MULTIPLIER,
        &format_stretch_multiplier(tenths),
    )
}

/// Reads the configured dictionary templates and the active template. Missing
/// or invalid stored values fall back to the built-in dict.cc default; legacy
/// databases that only have the old single `dictionary_template` key keep
/// working as a one-template configuration.
pub fn get_dictionary_settings(
    conn: &rusqlite::Connection,
) -> Result<crate::services::dictionary::DictionarySettings> {
    use crate::services::dictionary::{self, DictionarySettings};

    let active_raw = read_value(conn, DICTIONARY_TEMPLATE)?;
    if let Some(list) = read_value(conn, DICTIONARY_TEMPLATES)? {
        if let Some(settings) = dictionary::from_stored_list(&list, active_raw.as_deref()) {
            return Ok(settings);
        }
    }
    let template = active_raw
        .as_deref()
        .and_then(|raw| dictionary::normalize_template(raw).ok())
        .unwrap_or_else(|| dictionary::DEFAULT_TEMPLATE.to_string());
    Ok(DictionarySettings::single(template))
}

/// Stores the validated dictionary template list and active template.
pub fn set_dictionary_settings(
    conn: &rusqlite::Connection,
    settings: &crate::services::dictionary::DictionarySettings,
) -> Result<()> {
    write_value(conn, DICTIONARY_TEMPLATES, &settings.templates().join("\n"))?;
    write_value(conn, DICTIONARY_TEMPLATE, settings.active_template())
}

/// Reads the active external dictionary URL template. Missing or invalid
/// stored values fall back to the built-in dict.cc default.
pub fn get_dictionary_template(conn: &rusqlite::Connection) -> Result<String> {
    Ok(get_dictionary_settings(conn)?.active_template().to_string())
}

/// Stores an already validated single external dictionary URL template.
pub fn set_dictionary_template(conn: &rusqlite::Connection, template: &str) -> Result<()> {
    write_value(conn, DICTIONARY_TEMPLATE, template)
}

/// Reads the stored library sort column key.
pub fn get_library_sort(conn: &rusqlite::Connection) -> Result<Option<String>> {
    read_value(conn, LIBRARY_SORT)
}

/// Reads the stored library sort direction.
pub fn get_library_dir(conn: &rusqlite::Connection) -> Result<Option<String>> {
    read_value(conn, LIBRARY_DIR)
}

/// Stores the library sort column and direction.
pub fn set_library_sort(conn: &rusqlite::Connection, sort: &str, dir: &str) -> Result<()> {
    write_value(conn, LIBRARY_SORT, sort)?;
    write_value(conn, LIBRARY_DIR, dir)?;
    Ok(())
}

/// Clears the one-time likely-name stats backfill marker.
pub fn clear_likely_names_backfill(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM app_meta WHERE key = ?1",
        [LIKELY_NAMES_BACKFILL],
    )?;
    Ok(())
}

/// Stores the status shortcuts.
pub fn set_shortcuts(conn: &rusqlite::Connection, shortcuts: Shortcuts) -> Result<()> {
    shortcuts.validate().map_err(|error| match error {
        ShortcutError::Invalid => crate::db::DbError::Message("Ungültige Tastenkürzel".to_string()),
        ShortcutError::Reserved => {
            crate::db::DbError::Message("Reservierte Tastenkürzel".to_string())
        }
        ShortcutError::Duplicate => {
            crate::db::DbError::Message("Doppelte Tastenkürzel".to_string())
        }
    })?;
    write_value(conn, SHORTCUT_UNKNOWN, &shortcuts.unknown.to_string())?;
    write_value(conn, SHORTCUT_LEARNING, &shortcuts.learning.to_string())?;
    write_value(conn, SHORTCUT_KNOWN, &shortcuts.known.to_string())?;
    write_value(conn, SHORTCUT_IGNORED, &shortcuts.ignored.to_string())?;
    write_value(conn, SHORTCUT_TRANSLATE, &shortcuts.translate.to_string())?;
    write_value(conn, SHORTCUT_LOOKUP, shortcuts.lookup.as_str())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn missing_language_is_english_and_setting_roundtrips() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        assert_eq!(get_language(&conn).unwrap(), Lang::En);
        set_language(&conn, Lang::De).unwrap();
        assert_eq!(get_language(&conn).unwrap(), Lang::De);
        set_language(&conn, Lang::En).unwrap();
        assert_eq!(get_language(&conn).unwrap(), Lang::En);
    }

    #[test]
    fn internal_metadata_uses_app_meta_not_user_settings() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        crate::repo::settings::set_value(&conn, "pos_sync_stamp", "stamp").unwrap();
        let meta: String = conn
            .query_row(
                "SELECT value FROM app_meta WHERE key = 'pos_sync_stamp'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(meta, "stamp");
        let stored: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key = 'pos_sync_stamp'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, 0);
    }

    #[test]
    fn unknown_stored_value_falls_back_to_english() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('language', 'fr')",
            [],
        )
        .unwrap();
        assert_eq!(get_language(&conn).unwrap(), Lang::En);
    }

    #[test]
    fn hover_meaning_defaults_on_and_roundtrips() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        assert!(get_reader_hover_meaning(&conn).unwrap());
        set_reader_hover_meaning(&conn, false).unwrap();
        assert!(!get_reader_hover_meaning(&conn).unwrap());
        set_reader_hover_meaning(&conn, true).unwrap();
        assert!(get_reader_hover_meaning(&conn).unwrap());
    }

    #[test]
    fn stretch_multiplier_defaults_roundtrips_and_rejects_invalid_values() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        assert_eq!(
            get_reader_stretch_multiplier_tenths(&conn).unwrap(),
            DEFAULT_STRETCH_MULTIPLIER_TENTHS
        );
        // Legacy whole numbers are still accepted.
        write_value(&conn, READER_STRETCH_MULTIPLIER, "3").unwrap();
        assert_eq!(get_reader_stretch_multiplier_tenths(&conn).unwrap(), 30);
        set_reader_stretch_multiplier_tenths(&conn, 0).unwrap();
        assert_eq!(get_reader_stretch_multiplier_tenths(&conn).unwrap(), 0);
        set_reader_stretch_multiplier_tenths(&conn, 15).unwrap();
        assert_eq!(get_reader_stretch_multiplier_tenths(&conn).unwrap(), 15);
        assert_eq!(
            read_value(&conn, READER_STRETCH_MULTIPLIER)
                .unwrap()
                .as_deref(),
            Some("1.5")
        );
        set_reader_stretch_multiplier_tenths(&conn, 999).unwrap();
        assert_eq!(get_reader_stretch_multiplier_tenths(&conn).unwrap(), 100);

        for valid in [
            ("0", 0),
            ("0.5", 5),
            ("1.5", 15),
            ("10", 100),
            ("10.0", 100),
        ] {
            assert_eq!(parse_stretch_multiplier(valid.0), Some(valid.1));
        }
        for invalid in ["abc", "-1", "10.1", "11", "2.55", "2.", ".5", "2,5", ""] {
            assert_eq!(parse_stretch_multiplier(invalid), None, "{invalid:?}");
            write_value(&conn, READER_STRETCH_MULTIPLIER, invalid).unwrap();
            assert_eq!(
                get_reader_stretch_multiplier_tenths(&conn).unwrap(),
                DEFAULT_STRETCH_MULTIPLIER_TENTHS,
                "stored value {invalid:?} must fall back to the default"
            );
        }
        assert_eq!(format_stretch_multiplier(20), "2");
        assert_eq!(format_stretch_multiplier(15), "1.5");
    }

    #[test]
    fn shortcuts_roundtrip_and_invalid_stored_values_fall_back() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        assert_eq!(get_shortcuts(&conn).unwrap(), Shortcuts::default());

        let custom = Shortcuts {
            unknown: 'u',
            learning: 'l',
            known: 'k',
            ignored: 'i',
            translate: 'r',
            lookup: LookupShortcut::RightCtrl,
        };
        set_shortcuts(&conn, custom).unwrap();
        assert_eq!(get_shortcuts(&conn).unwrap(), custom);

        write_value(&conn, SHORTCUT_LOOKUP, "bogus").unwrap();
        let loaded = get_shortcuts(&conn).unwrap();
        assert_eq!(loaded.lookup, LookupShortcut::default());
        assert_eq!(loaded.unknown, 'u');

        write_value(&conn, SHORTCUT_KNOWN, "l").unwrap();
        assert_eq!(get_shortcuts(&conn).unwrap(), Shortcuts::default());
    }

    #[test]
    fn dictionary_template_defaults_roundtrips_and_invalid_falls_back() {
        use crate::services::dictionary::{normalize_rows, DictionarySettings};

        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let default = crate::services::dictionary::DEFAULT_TEMPLATE;
        assert_eq!(get_dictionary_template(&conn).unwrap(), default);

        set_dictionary_template(&conn, "https://example.org/?q={WORD}").unwrap();
        assert_eq!(
            get_dictionary_template(&conn).unwrap(),
            "https://example.org/?q={WORD}"
        );

        write_value(&conn, DICTIONARY_TEMPLATE, "not a valid url").unwrap();
        assert_eq!(get_dictionary_template(&conn).unwrap(), default);

        let rows = vec![
            "https://www.dict.cc/?s={WORD}".to_string(),
            "https://example.org/?q={WORD}".to_string(),
        ];
        let settings = normalize_rows(&rows, 1).unwrap();
        set_dictionary_settings(&conn, &settings).unwrap();
        assert_eq!(get_dictionary_settings(&conn).unwrap(), settings);
        assert_eq!(
            get_dictionary_template(&conn).unwrap(),
            "https://example.org/?q={WORD}"
        );

        // If the stored list is malformed, the active legacy key still wins.
        write_value(&conn, DICTIONARY_TEMPLATES, "not a valid url").unwrap();
        assert_eq!(
            get_dictionary_settings(&conn).unwrap(),
            DictionarySettings::single("https://example.org/?q={WORD}".to_string())
        );
    }
}
