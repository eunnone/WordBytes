//! External dictionary lookup links.
//!
//! The user can configure up to [`MAX_TEMPLATES`] URL templates containing the
//! placeholder `{WORD}` and choose which one is active. Every lookup button
//! fills that placeholder in the active template with the current word
//! (percent-encoded), so the app never has to call an external service itself.

pub const DEFAULT_TEMPLATE: &str = "https://www.dict.cc/?s={WORD}";
pub const WORD_PLACEHOLDER: &str = "{WORD}";
pub const MAX_TEMPLATES: usize = 5;
const MAX_TEMPLATE_LEN: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateError {
    MissingPlaceholder,
    UnsupportedScheme,
    InvalidUrl,
    TooLong,
    TooMany,
}

/// Validated dictionary templates with the index of the active lookup link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DictionarySettings {
    templates: Vec<String>,
    active: usize,
}

impl Default for DictionarySettings {
    fn default() -> Self {
        Self::single(DEFAULT_TEMPLATE.to_string())
    }
}

impl DictionarySettings {
    /// Builds settings from one already validated template.
    pub fn single(template: String) -> Self {
        Self {
            templates: vec![template],
            active: 0,
        }
    }

    pub fn templates(&self) -> &[String] {
        &self.templates
    }

    pub fn active(&self) -> usize {
        self.active
    }

    pub fn active_template(&self) -> &str {
        &self.templates[self.active]
    }
}

/// Validates and normalizes a dictionary URL template. A blank value resets
/// to the default dict.cc template.
pub fn normalize_template(raw: &str) -> Result<String, TemplateError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_TEMPLATE.to_string());
    }
    if trimmed.chars().count() > MAX_TEMPLATE_LEN {
        return Err(TemplateError::TooLong);
    }
    if !trimmed.contains(WORD_PLACEHOLDER) {
        return Err(TemplateError::MissingPlaceholder);
    }
    if trimmed.chars().any(|character| character.is_whitespace() || character.is_control()) {
        return Err(TemplateError::InvalidUrl);
    }
    let lower = trimmed.to_ascii_lowercase();
    let scheme_len = if lower.starts_with("https://") {
        "https://".len()
    } else if lower.starts_with("http://") {
        "http://".len()
    } else {
        return Err(TemplateError::UnsupportedScheme);
    };
    let remainder = &trimmed[scheme_len..];
    let host = remainder
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if host.is_empty() || host.starts_with(':') {
        return Err(TemplateError::InvalidUrl);
    }
    Ok(trimmed.to_string())
}

/// Validates submitted template rows, dropping blank rows. If every row is
/// blank the default dict.cc template is restored. `active_row` is the index
/// in `raw_rows`; when it points at a dropped/out-of-range row, the first
/// remaining template becomes active.
pub fn normalize_rows(
    raw_rows: &[String],
    active_row: usize,
) -> Result<DictionarySettings, TemplateError> {
    let mut kept: Vec<(usize, String)> = Vec::new();
    for (index, raw) in raw_rows.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if kept.len() >= MAX_TEMPLATES {
            return Err(TemplateError::TooMany);
        }
        kept.push((index, normalize_template(trimmed)?));
    }
    if kept.is_empty() {
        return Ok(DictionarySettings::default());
    }
    let active = kept
        .iter()
        .position(|(index, _)| *index == active_row)
        .unwrap_or(0);
    Ok(DictionarySettings {
        templates: kept.into_iter().map(|(_, template)| template).collect(),
        active,
    })
}

/// Keeps the non-blank submitted rows (including invalid values) so a
/// validation error can redisplay the user's draft without empty boxes.
pub fn draft_rows(raw_rows: &[String], active_row: usize) -> (Vec<String>, usize) {
    let mut templates = Vec::new();
    let mut active = 0;
    for (index, raw) in raw_rows.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if index == active_row {
            active = templates.len();
        }
        templates.push(trimmed.to_string());
    }
    if templates.is_empty() {
        return (vec![DEFAULT_TEMPLATE.to_string()], 0);
    }
    (templates, active)
}

/// Parses the newline-separated stored template list plus the legacy active
/// template key. Returns `None` when the stored list is unusable so callers
/// can fall back to the legacy single-template setting or the default.
pub fn from_stored_list(list: &str, active_template: Option<&str>) -> Option<DictionarySettings> {
    let mut templates = Vec::new();
    for line in list.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if templates.len() >= MAX_TEMPLATES {
            return None;
        }
        templates.push(normalize_template(trimmed).ok()?);
    }
    if templates.is_empty() {
        return None;
    }
    let active = active_template
        .and_then(|raw| normalize_template(raw).ok())
        .and_then(|active| templates.iter().position(|template| *template == active))
        .unwrap_or(0);
    Some(DictionarySettings { templates, active })
}

/// Fills the `{WORD}` placeholder with the percent-encoded search word.
pub fn lookup_url(template: &str, word: &str) -> String {
    let encoded = urlencoding::encode(word.trim());
    template.replace(WORD_PLACEHOLDER, &encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_is_dict_cc_and_encodes_words() {
        assert_eq!(
            lookup_url(DEFAULT_TEMPLATE, "Apfel"),
            "https://www.dict.cc/?s=Apfel"
        );
        assert_eq!(
            lookup_url(DEFAULT_TEMPLATE, "über"),
            "https://www.dict.cc/?s=%C3%BCber"
        );
        assert_eq!(
            lookup_url(DEFAULT_TEMPLATE, "an ru fen"),
            "https://www.dict.cc/?s=an%20ru%20fen"
        );
    }

    #[test]
    fn custom_templates_replace_every_placeholder() {
        let template = "https://example.org/search?lang=de&q={WORD}&from={WORD}";
        assert_eq!(lookup_url(template, "Haus"), "https://example.org/search?lang=de&q=Haus&from=Haus");
    }

    #[test]
    fn blank_resets_to_default_and_valid_templates_pass() {
        assert_eq!(normalize_template("  ").unwrap(), DEFAULT_TEMPLATE);
        assert_eq!(
            normalize_template(" https://de.example.com/dict/{WORD} ").unwrap(),
            "https://de.example.com/dict/{WORD}"
        );
        assert_eq!(
            normalize_template("http://localhost:8080/?q={WORD}").unwrap(),
            "http://localhost:8080/?q={WORD}"
        );
    }

    #[test]
    fn invalid_templates_are_rejected() {
        assert_eq!(
            normalize_template("https://example.org/search").unwrap_err(),
            TemplateError::MissingPlaceholder
        );
        assert_eq!(
            normalize_template("javascript:alert({WORD})").unwrap_err(),
            TemplateError::UnsupportedScheme
        );
        assert_eq!(
            normalize_template("ftp://example.org/{WORD}").unwrap_err(),
            TemplateError::UnsupportedScheme
        );
        assert_eq!(
            normalize_template("https://example.org/{WORD} more").unwrap_err(),
            TemplateError::InvalidUrl
        );
        assert_eq!(
            normalize_template("https://?q={WORD}").unwrap_err(),
            TemplateError::InvalidUrl
        );
        assert_eq!(
            normalize_template(&format!("https://example.org/?q={{WORD}}{}", "x".repeat(500)))
                .unwrap_err(),
            TemplateError::TooLong
        );
    }

    #[test]
    fn multiple_rows_drop_blanks_map_active_and_cap_at_five() {
        let rows = vec![
            "".to_string(),
            "https://example.org/?q={WORD}".to_string(),
            "   ".to_string(),
            "https://example.net/?w={WORD}".to_string(),
        ];
        let settings = normalize_rows(&rows, 3).unwrap();
        assert_eq!(
            settings.templates(),
            &[
                "https://example.org/?q={WORD}".to_string(),
                "https://example.net/?w={WORD}".to_string(),
            ]
        );
        assert_eq!(settings.active(), 1);
        assert_eq!(settings.active_template(), "https://example.net/?w={WORD}");

        // Selecting a blank row falls back to the first remaining template.
        let fallback = normalize_rows(&rows, 2).unwrap();
        assert_eq!(fallback.active(), 0);

        // All blank rows restore dict.cc.
        let default = normalize_rows(&["".to_string(), "  ".to_string()], 1).unwrap();
        assert_eq!(default, DictionarySettings::default());

        // Six non-empty rows exceed the limit; blank rows do not count.
        let mut five = vec![String::new(); 5];
        for (index, row) in five.iter_mut().enumerate() {
            *row = format!("https://example.org/{index}?q={{WORD}}");
        }
        assert!(normalize_rows(&five, 0).is_ok());
        five.push("https://example.org/5?q={WORD}".to_string());
        assert_eq!(normalize_rows(&five, 0).unwrap_err(), TemplateError::TooMany);
    }
}
