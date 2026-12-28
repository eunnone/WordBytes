//! Book sentence search and quality ranking for review cards.
//!
//! Uses the FTS5 `pages_fts` index to find candidate pages containing any
//! family form, splits them into sentences, and ranks the best contexts so the
//! user can request a short list on demand ("Show sentences").

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::Connection;

use crate::repo::{escape_like, TermRepo};
use crate::text::{normalize_key, segment, split_sentences, SegmentKind};

/// Number of ranked example sentences shown by the Review page.
pub const REVIEW_SENTENCE_LIMIT: usize = 5;

/// A ranked example sentence from a user's books.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentenceHit {
    pub sentence: String,
    pub text_id: i64,
    pub page_number: i64,
    pub text_title: String,
    pub score: i32,
}

impl SentenceHit {
    /// Review sentence links open the reader in preview mode; jumping to a
    /// sentence must not change library progress or reading statistics.
    pub fn url(&self) -> String {
        format!("/texts/{}/pages/{}?peek=1", self.text_id, self.page_number)
    }
}

/// Scores a sentence for review context quality. Returns `None` for sentences
/// that are too short, too long, or number-heavy to be useful examples.
///
/// The score favors medium-length German prose sentences:
/// ideal is roughly 10–18 learnable words and 60–180 characters, with a
/// normal sentence start and few/no numbers.
pub fn sentence_quality_score(sentence: &str) -> Option<i32> {
    let trimmed = sentence.trim();
    let chars = trimmed.chars().count();
    if !(20..=400).contains(&chars) {
        return None;
    }
    let segments = segment(trimmed);
    let word_count = segments.iter().filter(|part| part.key.is_some()).count();
    if !(4..=40).contains(&word_count) {
        return None;
    }
    let numeric_tokens = segments
        .iter()
        .filter(|part| {
            part.kind == SegmentKind::Number || part.text.chars().any(|character| character.is_ascii_digit())
        })
        .count();
    if numeric_tokens > 2 {
        return None;
    }

    let mut score = 0i32;
    score += if (10..=18).contains(&word_count) {
        50
    } else if (8..=22).contains(&word_count) {
        35
    } else if (6..=26).contains(&word_count) {
        20
    } else {
        5
    };
    score += if (60..=180).contains(&chars) {
        20
    } else if chars < 40 {
        -20
    } else if chars > 260 {
        -15
    } else {
        5
    };
    score -= numeric_tokens as i32 * 25;
    if trimmed.chars().next().is_some_and(char::is_uppercase) {
        score += 5;
    }
    let punctuation = trimmed
        .chars()
        .filter(|character| !character.is_alphanumeric() && !character.is_whitespace())
        .count();
    if punctuation > 8 {
        score -= (punctuation - 8) as i32 * 2;
    }
    Some(score)
}

fn fts_match_query(keys: &HashSet<String>) -> String {
    let mut sorted: Vec<&String> = keys.iter().filter(|key| !key.trim().is_empty()).collect();
    sorted.sort();
    sorted
        .into_iter()
        .map(|key| format!("\"{}\"", key.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" OR ")
}

struct CandidatePage {
    text_id: i64,
    page_number: i64,
    content: String,
    title: String,
}

fn fetch_pages_fts(conn: &Connection, match_query: &str) -> Result<Vec<CandidatePage>> {
    let mut stmt = conn.prepare(
        "SELECT p.text_id, p.page_number, p.content, t.title
           FROM pages_fts
           JOIN pages p ON p.id = pages_fts.rowid
           JOIN texts t ON t.id = p.text_id
          WHERE pages_fts MATCH ?1
          ORDER BY bm25(pages_fts), p.text_id, p.page_number
          LIMIT 150",
    )?;
    let rows = stmt.query_map([match_query], |row| {
        Ok(CandidatePage {
            text_id: row.get(0)?,
            page_number: row.get(1)?,
            content: row.get(2)?,
            title: row.get(3)?,
        })
    })?;
    let mut pages = Vec::new();
    for row in rows {
        pages.push(row?);
    }
    Ok(pages)
}

fn fetch_pages_like(conn: &Connection, keys: &HashSet<String>) -> Result<Vec<CandidatePage>> {
    let mut sorted: Vec<&String> = keys.iter().filter(|key| !key.trim().is_empty()).collect();
    sorted.sort();
    if sorted.is_empty() {
        return Ok(Vec::new());
    }
    let mut clauses = Vec::new();
    let mut values: Vec<String> = Vec::new();
    for key in sorted.into_iter().take(40) {
        clauses.push("p.content LIKE '%' || ? || '%' ESCAPE '\\'".to_string());
        values.push(escape_like(key));
    }
    let sql = format!(
        "SELECT p.text_id, p.page_number, p.content, t.title
           FROM pages p
           JOIN texts t ON t.id = p.text_id
          WHERE {}
          ORDER BY p.text_id DESC, p.page_number ASC
          LIMIT 150",
        clauses.join(" OR ")
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(values.iter()), |row| {
        Ok(CandidatePage {
            text_id: row.get(0)?,
            page_number: row.get(1)?,
            content: row.get(2)?,
            title: row.get(3)?,
        })
    })?;
    let mut pages = Vec::new();
    for row in rows {
        pages.push(row?);
    }
    Ok(pages)
}

fn sentence_contains_family(sentence: &str, keys: &HashSet<String>, phrase_text: &str) -> bool {
    for part in segment(sentence) {
        if let Some(key) = part.key {
            if keys.contains(&key) {
                return true;
            }
        }
    }
    if phrase_text.contains(' ') && !phrase_text.trim().is_empty() {
        let needle = phrase_text.trim().to_lowercase();
        if sentence.to_lowercase().contains(&needle) {
            return true;
        }
    }
    for key in keys {
        if key.contains(' ') && sentence.to_lowercase().contains(key) {
            return true;
        }
    }
    false
}

/// Finds the best sentences for a base term family across all books.
pub fn sentence_hits(conn: &Connection, term_id: i64, limit: usize) -> Result<Vec<SentenceHit>> {
    let repo = TermRepo::new(conn);
    let Some(term) = repo.find_by_ids(&[term_id])?.into_iter().next() else {
        return Ok(Vec::new());
    };
    let family_ids = repo.family_ids(term_id)?;
    let family_terms = repo.find_by_ids(&family_ids)?;

    let mut keys: HashSet<String> = family_terms
        .iter()
        .map(|term| term.text_lc.clone())
        .filter(|key| !key.trim().is_empty())
        .collect();
    keys.insert(term.text_lc.clone());
    // Include surface forms known from the lemma index too, so a Learning
    // base can show sentences with forms that were not saved as terms.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT DISTINCT surface_key FROM lemma_index WHERE lemma_key = ?1",
    ) {
        if let Ok(rows) = stmt.query_map([&term.text_lc], |row| row.get::<_, String>(0)) {
            for row in rows.flatten() {
                if !row.trim().is_empty() {
                    keys.insert(row);
                }
            }
        }
    }

    let match_query = fts_match_query(&keys);
    let pages = if match_query.is_empty() {
        Vec::new()
    } else {
        fetch_pages_fts(conn, &match_query).or_else(|_| fetch_pages_like(conn, &keys))?
    };

    let phrase_text = term.text.clone();
    let mut seen = HashSet::new();
    let mut hits: Vec<SentenceHit> = Vec::new();
    for page in pages {
        for paragraph in page.content.split("\n\n") {
            for sentence in split_sentences(paragraph) {
                let trimmed = sentence.trim();
                if !sentence_contains_family(trimmed, &keys, &phrase_text) {
                    continue;
                }
                let Some(score) = sentence_quality_score(trimmed) else {
                    continue;
                };
                let dedup = normalize_key(trimmed);
                if !seen.insert(dedup) {
                    continue;
                }
                hits.push(SentenceHit {
                    sentence: trimmed.to_string(),
                    text_id: page.text_id,
                    page_number: page.page_number,
                    text_title: page.title.clone(),
                    score,
                });
            }
        }
    }
    hits.sort_by(|left, right| {
        right
            .score
            .cmp(&left.score)
            .then_with(|| left.sentence.chars().count().cmp(&right.sentence.chars().count()))
            .then_with(|| left.text_id.cmp(&right.text_id))
            .then_with(|| left.page_number.cmp(&right.page_number))
            .then_with(|| left.sentence.cmp(&right.sentence))
    });
    hits.truncate(limit);
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;
    use crate::services::import_text;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn quality_rejects_fragments_numbers_and_prefers_medium_sentences() {
        assert!(sentence_quality_score("Zu kurz.").is_none());
        assert!(sentence_quality_score("Im Jahr 1999 kamen 300 Leute aus 12 Städten und 5 Ländern an.").is_none());
        let good = sentence_quality_score(
            "Der alte Mann ging langsam durch den stillen Wald nach Hause.",
        )
        .unwrap();
        let long = sentence_quality_score(
            "Der alte Mann ging langsam durch den sehr langen stillen Wald und erzählte dabei allen Kindern von seiner Reise durch viele Länder, die er vor langer Zeit besucht hatte, ohne jemals müde zu werden.",
        )
        .unwrap();
        assert!(good > long, "medium sentence should outrank very long one");
        assert!(sentence_quality_score("Das kostet 5 Euro.").is_none());
    }

    #[test]
    fn sentence_hits_find_family_forms_and_rank_quality() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Der Hund bellt. Der junge Hund mit dem braunen Fell läuft über die große Wiese am Fluss. \
             Im Jahr 2020 hatten 3 Hunde 12 Knochen.",
            150,
        )
        .unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Hund", "dog", "", None, Status::Learning, &[])
            .unwrap();
        let term_id = TermRepo::new(&conn)
            .find_by_lc("hund")
            .unwrap()
            .unwrap()
            .id;
        let hits = sentence_hits(&conn, term_id, 10).unwrap();
        assert!(!hits.is_empty());
        assert!(
            hits[0].sentence.contains("über die große Wiese"),
            "best quality sentence should rank first: {hits:?}"
        );
        assert!(hits.iter().all(|hit| hit.text_id == 1 && hit.page_number == 1));
        assert!(hits.len() <= 10);
    }

    #[test]
    fn sentence_hits_returns_at_most_five_top_sentences() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let text = "Der kleine Hund läuft heute durch den schönen Garten am Fluss. \
                    Gestern sah der große Hund den kleinen Vogel im hohen Gras. \
                    Bald wird der junge Hund wieder durch den stillen Wald streifen. \
                    Im Sommer schwimmt der braune Hund fröhlich im kühlen See. \
                    Am Abend schläft der müde Hund ruhig neben dem warmen Ofen. \
                    Am Morgen weckt der treue Hund die ganze Familie mit seinem Bellen. \
                    Manchmal träumt der kleine Hund von einem langen Ausflug ins Grüne.";
        import_text(&mut conn, "Buch", text, 150).unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Hund", "dog", "", None, Status::Learning, &[])
            .unwrap();
        let term_id = repo.find_by_lc("hund").unwrap().unwrap().id;
        let hits = sentence_hits(&conn, term_id, REVIEW_SENTENCE_LIMIT).unwrap();
        assert_eq!(hits.len(), 5);
    }

    #[test]
    fn sentence_hits_include_linked_forms() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Die Hunde laufen schnell durch den Park.",
            150,
        )
        .unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Hund", "dog", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Hunde", "", "", None, Status::Learning, &[])
            .unwrap();
        let base = repo.find_by_lc("hund").unwrap().unwrap().id;
        let form = repo.find_by_lc("hunde").unwrap().unwrap().id;
        crate::services::families::link_parent(
            &conn,
            form,
            base,
            crate::models::ParentSource::Manual,
        )
        .unwrap();
        let hits = sentence_hits(&conn, base, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].sentence.contains("Hunde"));
    }
    #[test]
    fn sentence_hits_falls_back_to_like_when_fts_is_unavailable() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Der braune Hund l?uft durch den stillen Wald.",
            150,
        )
        .unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Hund", "dog", "", None, Status::Learning, &[])
            .unwrap();
        let term_id = repo.find_by_lc("hund").unwrap().unwrap().id;
        conn.execute("DROP TABLE pages_fts", []).unwrap();

        let hits = sentence_hits(&conn, term_id, REVIEW_SENTENCE_LIMIT).unwrap();
        assert_eq!(hits.len(), 1, "like fallback should find the sentence");
        assert!(hits[0].sentence.contains("Hund"));
    }

}
