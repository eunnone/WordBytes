//! Anki-friendly export for the Lab.
//!
//! Produces a portable TSV/CSV table of vocabulary entries. Base-word families
//! are exported once by default; forms can optionally be included and inherit
//! their base word's meaning/example.

use std::collections::HashMap;

use anyhow::Result;

use crate::models::{Status, Term, TermKind, TermQuery, TermSort};
use crate::repo::TermRepo;

/// Output format of the Anki export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnkiFormat {
    Tsv,
    Csv,
}

impl AnkiFormat {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim) {
            Some("csv") => Self::Csv,
            _ => Self::Tsv,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Tsv => "tsv",
            Self::Csv => "csv",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Tsv => "txt",
            Self::Csv => "csv",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Tsv => "text/tab-separated-values; charset=utf-8",
            Self::Csv => "text/csv; charset=utf-8",
        }
    }
}

/// Parameters of the Anki export.
#[derive(Debug, Clone)]
pub struct AnkiExportParams {
    pub kind: TermKind,
    pub statuses: Vec<Status>,
    pub only_with_meaning: bool,
    pub format: AnkiFormat,
}

impl Default for AnkiExportParams {
    fn default() -> Self {
        Self {
            kind: TermKind::Base,
            statuses: Status::all().to_vec(),
            only_with_meaning: false,
            format: AnkiFormat::Tsv,
        }
    }
}

/// One exported row before formatting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnkiRow {
    pub front: String,
    pub back: String,
    pub example: String,
    pub tags: String,
}

impl AnkiRow {
    pub fn fields(&self) -> [&str; 4] {
        [&self.front, &self.back, &self.example, &self.tags]
    }
}

/// Builds the export rows according to `params`.
pub fn anki_rows(conn: &rusqlite::Connection, params: &AnkiExportParams) -> Result<Vec<AnkiRow>> {
    let repo = TermRepo::new(conn);
    let query = TermQuery {
        search: None,
        status: None,
        pos: None,
        sort: TermSort::Alphabetical,
        descending: false,
        kind: params.kind,
        base: None,
        page: 1,
        per_page: 1,
    };
    let terms = repo.list_all(&query)?;
    let parent_ids: Vec<i64> = terms.iter().filter_map(|term| term.parent_id).collect();
    let parents: HashMap<i64, Term> = repo
        .find_by_ids(&parent_ids)?
        .into_iter()
        .map(|term| (term.id, term))
        .collect();
    let all_ids: Vec<i64> = terms
        .iter()
        .map(|term| term.id)
        .chain(parent_ids.iter().copied())
        .collect();
    let attributes = repo.attributes_for_ids(&all_ids)?;

    let attr = |term_id: i64, key: &str| -> String {
        attributes
            .get(&term_id)
            .and_then(|rows| {
                rows.iter()
                    .find(|(attr_key, _)| attr_key.eq_ignore_ascii_case(key))
                    .map(|(_, value)| value.trim().to_string())
            })
            .unwrap_or_default()
    };

    let mut rows = Vec::new();
    for term in terms {
        if !params.statuses.contains(&term.status) {
            continue;
        }
        let parent = term.parent_id.and_then(|id| parents.get(&id));

        let meaning = match parent {
            Some(parent) if !parent.meaning.trim().is_empty() => parent.meaning.trim(),
            _ => term.meaning.trim(),
        };
        if params.only_with_meaning && meaning.is_empty() {
            continue;
        }
        let example = match parent {
            Some(parent) if !parent.example_sentence.trim().is_empty() => {
                parent.example_sentence.trim()
            }
            _ => term.example_sentence.trim(),
        };
        let gender = match parent {
            Some(parent) if !attr(parent.id, "gender").is_empty() => attr(parent.id, "gender"),
            _ => attr(term.id, "gender"),
        };
        let plural = match parent {
            Some(parent) if !attr(parent.id, "plural").is_empty() => attr(parent.id, "plural"),
            _ => attr(term.id, "plural"),
        };
        let pos = term
            .pos
            .clone()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| parent.and_then(|parent| parent.pos.clone()))
            .or_else(|| {
                let value = attr(term.id, "pos");
                (!value.is_empty()).then_some(value)
            })
            .unwrap_or_default();

        let front = if gender.is_empty() {
            term.text.clone()
        } else {
            let gender = gender.to_lowercase();
            format!("{} {}", gender, term.text)
        };
        let mut back = if meaning.is_empty() {
            String::new()
        } else {
            meaning.to_string()
        };
        if !plural.is_empty() {
            if !back.is_empty() {
                back.push_str(" · ");
            }
            back.push_str("Plural: ");
            back.push_str(&plural);
        }
        let mut tags = format!("wordbytes status-{}", term.status.key());
        if !pos.is_empty() {
            tags.push_str(" pos-");
            tags.push_str(&pos.replace([' ', '_'], "-"));
        }

        rows.push(AnkiRow {
            front,
            back,
            example: example.to_string(),
            tags,
        });
    }
    Ok(rows)
}

fn clean_tsv_field(value: &str) -> String {
    value
        .chars()
        .map(|character| match character {
            '\t' | '\r' | '\n' => ' ',
            other => other,
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Serializes export rows as Anki-importable TSV or CSV bytes.
pub fn export_anki_bytes(rows: &[AnkiRow], format: AnkiFormat) -> Result<Vec<u8>> {
    match format {
        AnkiFormat::Tsv => {
            let mut out = String::new();
            for row in rows {
                let fields = row.fields().map(clean_tsv_field);
                out.push_str(&fields.join("\t"));
                out.push('\n');
            }
            Ok(out.into_bytes())
        }
        AnkiFormat::Csv => {
            let mut writer = csv::WriterBuilder::new().from_writer(Vec::new());
            writer.write_record(["Front", "Back", "Example", "Tags"])?;
            for row in rows {
                writer.write_record(row.fields())?;
            }
            let body = writer.into_inner()?;
            let mut output = Vec::with_capacity(body.len() + 3);
            output.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            output.extend_from_slice(&body);
            Ok(output)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn base_export_uses_article_meaning_and_tags() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Hund",
            "dog",
            "Der Hund bellt.",
            Some(20),
            Status::Learning,
            &[
                ("gender".to_string(), "der".to_string()),
                ("plural".to_string(), "Hunde".to_string()),
            ],
        )
        .unwrap();

        let rows = anki_rows(
            &conn,
            &AnkiExportParams {
                kind: TermKind::Base,
                statuses: vec![Status::Learning],
                only_with_meaning: false,
                format: AnkiFormat::Tsv,
            },
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].front, "der Hund");
        assert_eq!(rows[0].back, "dog · Plural: Hunde");
        assert_eq!(rows[0].example, "Der Hund bellt.");
        assert!(rows[0].tags.contains("wordbytes"));
        assert!(rows[0].tags.contains("status-learning"));
    }

    #[test]
    fn tsv_and_csv_formats_are_laid_out_as_expected() {
        let rows = vec![AnkiRow {
            front: "der Hund".into(),
            back: "dog".into(),
            example: "Der Hund bellt.".into(),
            tags: "wordbytes status-learning".into(),
        }];
        let tsv = String::from_utf8(export_anki_bytes(&rows, AnkiFormat::Tsv).unwrap()).unwrap();
        assert_eq!(
            tsv,
            "der Hund\tdog\tDer Hund bellt.\twordbytes status-learning\n"
        );
        let csv = String::from_utf8(export_anki_bytes(&rows, AnkiFormat::Csv).unwrap()).unwrap();
        assert!(csv.starts_with('\u{feff}'));
        assert!(csv.contains("Front,Back,Example,Tags"));
        assert!(csv.contains("der Hund,dog,Der Hund bellt.,wordbytes status-learning"));
    }

    #[test]
    fn only_with_meaning_and_status_filter_apply() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Baum", "", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Katze", "cat", "", None, Status::Known, &[])
            .unwrap();

        let rows = anki_rows(
            &conn,
            &AnkiExportParams {
                kind: TermKind::Base,
                statuses: vec![Status::Learning],
                only_with_meaning: true,
                format: AnkiFormat::Tsv,
            },
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].front, "Haus");
    }
}
