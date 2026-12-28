//! Repository for vocabulary. Contains all SQL access to `terms` and
//! `term_attributes`.

mod family;
mod lookup;
mod query;

pub use family::apply_position_updates;

use std::collections::HashSet;

use rusqlite::Row;

use crate::models::{Status, Term};
use crate::text::normalize_key;

const TERM_COLUMNS: &str = "id, text, text_lc, meaning, example_sentence, frequency_rank, status, parent_id, NULLIF(pos, '')";
const UNTOUCHED_UNKNOWN_WHERE: &str = "status = ? AND meaning = '' AND example_sentence = ''
     AND frequency_rank IS NULL
     AND NOT EXISTS (SELECT 1 FROM term_attributes a WHERE a.term_id = terms.id)
     AND NOT EXISTS (SELECT 1 FROM terms child WHERE child.parent_id = terms.id)";

/// Result of a seed upsert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpsertOutcome {
    Inserted,
    Updated,
}

/// Repository for vocabulary. All methods operate on a borrowed
/// connection; transactions are started by the calling services.
pub struct TermRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> TermRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }
}

fn map_term(row: &Row<'_>) -> rusqlite::Result<Term> {
    let status: i32 = row.get(6)?;
    let status = Status::from_i32(status).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            6,
            rusqlite::types::Type::Integer,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid term status {status}"),
            )),
        )
    })?;
    Ok(Term {
        id: row.get(0)?,
        text: row.get(1)?,
        text_lc: row.get(2)?,
        meaning: row.get(3)?,
        example_sentence: row.get(4)?,
        frequency_rank: row.get(5)?,
        status,
        parent_id: row.get(7)?,
        pos: row.get(8)?,
    })
}

/// Normalizes a part-of-speech input to its canonical storage key.
/// Unknown or empty input becomes `""` (the unknown-POS identity value).
pub(crate) fn normalize_pos_key(pos: &str) -> String {
    let trimmed = pos.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    crate::models::Pos::from_key(trimmed)
        .or_else(|| crate::models::Pos::from_attribute(trimmed))
        .or_else(|| crate::models::Pos::from_tag(trimmed))
        .map(|pos| pos.key().to_string())
        .unwrap_or_default()
}

pub(crate) fn placeholders(count: usize) -> String {
    vec!["?"; count].join(",")
}

/// Removes duplicate IDs while preserving order. This matches
/// the effect of a single `IN (...)` and prevents double counting.
pub(crate) fn unique_ids(ids: &[i64]) -> Vec<i64> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for id in ids {
        if seen.insert(*id) {
            unique.push(*id);
        }
    }
    unique
}

/// Normalizes keys and removes duplicates while preserving order.
fn normalize_keys(keys: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::new();
    for key in keys {
        let key = normalize_key(key);
        if seen.insert(key.clone()) {
            normalized.push(key);
        }
    }
    normalized
}

/// Returns the current UTC time as an RFC 3339 timestamp in seconds.
fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{TermKind, TermQuery, TermSort, TermUpdate};
    use rusqlite::params;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    /// Creates `count` vocabulary items with a prepared statement inside the
    /// given transaction.
    fn seed_terms(tx: &rusqlite::Transaction<'_>, count: usize) -> Vec<i64> {
        let now = now_iso();
        let mut ids = Vec::with_capacity(count);
        let mut stmt = tx
            .prepare(
                "INSERT INTO terms
                    (text, text_lc, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                 VALUES (?1, ?2, '', '', NULL, ?3, ?4, ?4)",
            )
            .unwrap();
        for i in 0..count {
            let text = format!("wort{i:04}");
            let key = normalize_key(&text);
            stmt.execute(params![&text, &key, Status::Unknown.as_i32(), &now])
                .unwrap();
            ids.push(tx.last_insert_rowid());
        }
        ids
    }

    #[test]
    fn set_status_handles_large_id_lists_in_chunks() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let tx = conn.transaction().unwrap();
        let ids = seed_terms(&tx, 1_200);
        let repo = TermRepo::new(&tx);

        assert_eq!(repo.set_status(&ids, Status::Known).unwrap(), 1_200);
        for id in [ids[0], ids[499], ids[500], ids[1_199]] {
            let term = repo.find_by_ids(&[id]).unwrap().into_iter().next().unwrap();
            assert_eq!(term.status, Status::Known);
        }

        tx.commit().unwrap();
    }

    #[test]
    fn find_by_ids_handles_large_id_lists_in_chunks() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let tx = conn.transaction().unwrap();
        let ids = seed_terms(&tx, 620);
        let repo = TermRepo::new(&tx);

        let terms = repo.find_by_ids(&ids).unwrap();
        assert_eq!(terms.len(), 620);
        assert_eq!(terms.first().unwrap().id, ids[0]);
        assert_eq!(terms.last().unwrap().id, ids[619]);
        assert!(terms.iter().all(|term| term.text.starts_with("wort")));

        tx.commit().unwrap();
    }

    #[test]
    fn insert_and_find_by_lc_is_case_insensitive() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        let out = repo
            .upsert_seed("Haus", "house", "", Some(10), Status::Unknown, &[])
            .unwrap();
        assert!(matches!(out, UpsertOutcome::Inserted));
        let t = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(t.text, "Haus");
        assert_eq!(t.meaning, "house");
        assert_eq!(t.frequency_rank, Some(10));
    }

    #[test]
    fn upsert_updates_fields_but_preserves_status() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("gehen", "to go", "", None, Status::Unknown, &[])
            .unwrap();
        let id = repo.find_by_lc("gehen").unwrap().unwrap().id;
        repo.update(
            id,
            &TermUpdate {
                meaning: "go".into(),
                example_sentence: "".into(),
                frequency_rank: Some(5),
                status: Status::Known,
            },
        )
        .unwrap();
        let out = repo
            .upsert_seed("Gehen", "to walk", "", Some(6), Status::Unknown, &[])
            .unwrap();
        assert!(matches!(out, UpsertOutcome::Updated));
        let t = repo.find_by_lc("gehen").unwrap().unwrap();
        assert_eq!(t.meaning, "to walk");
        assert_eq!(t.status, Status::Known);
    }

    #[test]
    fn forms_never_carry_their_own_frequency_rank() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(10), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", Some(999), Status::Unknown, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap();
        let haeuser = repo.find_by_lc("häuser").unwrap().unwrap();
        assert_eq!(haeuser.frequency_rank, Some(999));

        // Linking as a form clears the form's own rank; the base keeps its.
        repo.set_parent(haeuser.id, haus.id, crate::models::ParentSource::Manual)
            .unwrap();
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().frequency_rank,
            None
        );
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().frequency_rank,
            Some(10)
        );

        // Neither an edit nor a seed re-import may assign a rank to a form.
        repo.update(
            haeuser.id,
            &TermUpdate {
                meaning: "houses".into(),
                example_sentence: "".into(),
                frequency_rank: Some(5),
                status: Status::Unknown,
            },
        )
        .unwrap();
        repo.upsert_seed("Häuser", "", "", Some(7), Status::Unknown, &[])
            .unwrap();
        let form = repo.find_by_lc("häuser").unwrap().unwrap();
        assert_eq!(form.frequency_rank, None);
        assert_eq!(form.meaning, "houses");
    }

    #[test]
    fn ensure_terms_with_status_inserts_missing_with_display_form() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("haus", "house", "", None, Status::Learning, &[])
            .unwrap();
        let inserted = repo
            .ensure_terms_with_status(
                &[
                    ("Haus".to_string(), "haus".to_string()),
                    ("Baum".to_string(), "baum".to_string()),
                    ("Baum".to_string(), "baum".to_string()),
                ],
                Status::Known,
            )
            .unwrap();
        assert_eq!(inserted, 1);
        let haus = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(
            haus.status,
            Status::Learning,
            "existing status must not change"
        );
        let baum = repo.find_by_lc("baum").unwrap().unwrap();
        assert_eq!(baum.status, Status::Known);
        assert_eq!(baum.text, "Baum", "display form must survive");
    }

    #[test]
    fn cleanup_targets_only_untouched_unknowns() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Katze", "", "", None, Status::Known, &[])
            .unwrap();
        repo.upsert_seed(
            "Hund",
            "",
            "",
            None,
            Status::Unknown,
            &[("gender".to_string(), "der".to_string())],
        )
        .unwrap();
        repo.upsert_seed("Beispiel", "", "Ein Satz", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Rang", "", "", Some(5), Status::Unknown, &[])
            .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 1);
        assert_eq!(repo.delete_untouched_unknowns().unwrap(), 1);
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 0);
        assert!(repo.find_by_lc("baum").unwrap().is_some());
        assert!(repo.find_by_lc("katze").unwrap().is_some());
        assert!(repo.find_by_lc("hund").unwrap().is_some());
        assert!(repo.find_by_lc("beispiel").unwrap().is_some());
        assert!(repo.find_by_lc("rang").unwrap().is_some());
        assert!(repo.find_by_lc("haus").unwrap().is_none());
    }

    #[test]
    fn delete_removes_one_term_and_leaves_ranks_and_forms() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(5), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", Some(6), Status::Known, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap().id;
        let haeuser = repo.find_by_lc("häuser").unwrap().unwrap().id;
        repo.set_parent(haeuser, haus, crate::models::ParentSource::Manual)
            .unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'der')",
            [haus],
        )
        .unwrap();

        assert!(repo.delete(haus).unwrap());
        assert!(repo.find_by_lc("haus").unwrap().is_none());
        // The form survives as a base word of its own (ON DELETE SET NULL).
        let form = repo.find_by_lc("häuser").unwrap().unwrap();
        assert_eq!(form.parent_id, None);
        // Ranks are never shifted by a delete.
        let baum = repo.find_by_lc("baum").unwrap().unwrap();
        assert_eq!(baum.frequency_rank, Some(6));
        let attrs: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM term_attributes WHERE term_id = ?1",
                [haus],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(attrs, 0);
        assert!(!repo.delete(haus).unwrap());
    }

    #[test]
    fn cleanup_never_deletes_a_base_word_that_has_forms() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap().id;
        let haeuser = repo.find_by_lc("häuser").unwrap().unwrap().id;
        repo.set_parent(haeuser, haus, crate::models::ParentSource::Manual)
            .unwrap();

        assert_eq!(repo.count_untouched_unknowns().unwrap(), 1);
        assert_eq!(repo.delete_untouched_unknowns().unwrap(), 1);
        assert!(repo.find_by_lc("haus").unwrap().is_some());
        assert!(repo.find_by_lc("häuser").unwrap().is_none());
    }

    #[test]
    fn set_status_updates_many_and_set_unknowns_known_only_unknowns() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for w in ["a", "b", "c"] {
            repo.upsert_seed(w, "", "", None, Status::Unknown, &[])
                .unwrap();
        }
        let b = repo.find_by_lc("b").unwrap().unwrap().id;
        repo.update(
            b,
            &TermUpdate {
                meaning: "".into(),
                example_sentence: "".into(),
                frequency_rank: None,
                status: Status::Learning,
            },
        )
        .unwrap();
        assert_eq!(
            repo.set_unknowns_known(&["a".into(), "b".into()]).unwrap(),
            1
        );
        assert_eq!(repo.find_by_lc("a").unwrap().unwrap().status, Status::Known);
        assert_eq!(
            repo.find_by_lc("b").unwrap().unwrap().status,
            Status::Learning
        );
    }

    #[test]
    fn list_filters_searches_sorts_and_paginates() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for i in 0..25 {
            let status = if i % 2 == 0 {
                Status::Unknown
            } else {
                Status::Known
            };
            repo.upsert_seed(
                &format!("wort{i:02}"),
                if i == 0 { "Haus" } else { "" },
                "",
                Some(i + 1),
                status,
                &[],
            )
            .unwrap();
        }
        let q = TermQuery {
            search: None,
            status: Some(Status::Unknown),
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 10,
        };
        assert_eq!(repo.count(&q).unwrap(), 13);
        assert_eq!(repo.list(&q).unwrap().len(), 10);
        let q2 = TermQuery {
            search: Some("Haus".into()),
            status: None,
            pos: None,
            sort: TermSort::Frequency,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 10,
        };
        assert_eq!(repo.list(&q2).unwrap().len(), 1);
    }

    #[test]
    fn list_ids_returns_every_match_without_pagination() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for i in 0..120 {
            repo.upsert_seed(
                &format!("treffer{i:03}"),
                "",
                "",
                None,
                Status::Unknown,
                &[],
            )
            .unwrap();
        }
        repo.upsert_seed("ausschluss", "", "", None, Status::Unknown, &[])
            .unwrap();

        let q = TermQuery {
            search: Some("treffer".into()),
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        };
        let ids = repo.list_ids(&q).unwrap();
        assert_eq!(ids.len(), 120);
    }

    #[test]
    fn search_matches_capitalized_umlaut_headwords() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Übung", "exercise", "", None, Status::Unknown, &[])
            .unwrap();

        for search in ["Übung", "übung", "ÜBUNG"] {
            let q = TermQuery {
                search: Some(search.into()),
                status: None,
                pos: None,
                sort: TermSort::Alphabetical,
                descending: false,
                kind: TermKind::All,
                base: None,
                page: 1,
                per_page: 10,
            };
            let terms = repo.list(&q).unwrap();
            assert_eq!(terms.len(), 1, "list search {search:?}");
            assert_eq!(terms[0].text, "Übung", "list search {search:?}");
            assert_eq!(repo.count(&q).unwrap(), 1, "count search {search:?}");
        }
    }

    #[test]
    fn search_treats_like_wildcards_literally() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", None, Status::Unknown, &[])
            .unwrap();

        let q = TermQuery {
            search: Some("100%".into()),
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        };
        assert_eq!(repo.count(&q).unwrap(), 0, "% darf nicht alles matchen");
        assert!(repo.list(&q).unwrap().is_empty());

        let q = TermQuery {
            search: Some("_".into()),
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        };
        assert_eq!(
            repo.count(&q).unwrap(),
            0,
            "_ darf nicht ein Zeichen matchen"
        );
    }

    #[test]
    fn cached_cleanup_count_invalidates_after_term_and_attribute_writes() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Unknown, &[])
            .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 1);
        let haus = repo.find_by_lc("haus").unwrap().unwrap();
        repo.update(
            haus.id,
            &TermUpdate {
                meaning: "house".into(),
                example_sentence: "".into(),
                frequency_rank: None,
                status: Status::Unknown,
            },
        )
        .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 0);
        repo.update(
            haus.id,
            &TermUpdate {
                meaning: "".into(),
                example_sentence: "".into(),
                frequency_rank: None,
                status: Status::Unknown,
            },
        )
        .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 1);
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'das')",
            [haus.id],
        )
        .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 0);
        conn.execute(
            "DELETE FROM term_attributes WHERE term_id = ?1 AND key = 'gender'",
            [haus.id],
        )
        .unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 1);
        repo.delete(haus.id).unwrap();
        assert_eq!(repo.count_untouched_unknowns().unwrap(), 0);
    }

    #[test]
    fn search_fts_matches_text_meaning_and_example_and_tracks_updates() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Haus",
            "house",
            "Das Haus ist gross",
            None,
            Status::Unknown,
            &[],
        )
        .unwrap();
        repo.upsert_seed(
            "Baum",
            "tree",
            "Ein Baum steht hier",
            None,
            Status::Unknown,
            &[],
        )
        .unwrap();
        let search = |term: &str| TermQuery {
            search: Some(term.into()),
            status: None,
            pos: None,
            sort: TermSort::Alphabetical,
            descending: false,
            kind: TermKind::All,
            base: None,
            page: 1,
            per_page: 100,
        };
        assert_eq!(repo.count(&search("house")).unwrap(), 1);
        assert_eq!(repo.count(&search("ist gross")).unwrap(), 1);
        assert_eq!(repo.count(&search("HAUS")).unwrap(), 1);
        assert_eq!(repo.count(&search("sagte \"hallo\"")).unwrap(), 0);
        let haus = repo.find_by_lc("haus").unwrap().unwrap();
        repo.update(
            haus.id,
            &TermUpdate {
                meaning: "building".into(),
                example_sentence: "Ein neues Gebaeude".into(),
                frequency_rank: None,
                status: Status::Unknown,
            },
        )
        .unwrap();
        assert_eq!(repo.count(&search("house")).unwrap(), 0);
        assert_eq!(repo.count(&search("building")).unwrap(), 1);
        assert_eq!(repo.count(&search("Gebaeude")).unwrap(), 1);
        repo.set_text(haus.id, "Gebaeude").unwrap();
        assert_eq!(repo.count(&search("Gebaeude")).unwrap(), 1);
    }

    #[test]
    fn attributes_roundtrip() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Haus",
            "house",
            "",
            None,
            Status::Unknown,
            &[("gender".into(), "das".into())],
        )
        .unwrap();
        let id = repo.find_by_lc("haus").unwrap().unwrap().id;
        assert_eq!(
            repo.attributes(id).unwrap(),
            vec![("gender".to_string(), "das".to_string())]
        );
        assert_eq!(repo.attribute_keys().unwrap(), vec!["gender".to_string()]);
    }

    #[test]
    fn attributes_for_ids_batches_and_omits_terms_without_attributes() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Haus",
            "house",
            "",
            None,
            Status::Unknown,
            &[
                ("gender".into(), "das".into()),
                ("plural".into(), "Häuser".into()),
            ],
        )
        .unwrap();
        repo.upsert_seed("Baum", "tree", "", None, Status::Unknown, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap().id;
        let baum = repo.find_by_lc("baum").unwrap().unwrap().id;

        let batched = repo.attributes_for_ids(&[haus, baum]).unwrap();
        assert_eq!(
            batched.get(&haus).unwrap(),
            &vec![
                ("gender".to_string(), "das".to_string()),
                ("plural".to_string(), "Häuser".to_string())
            ]
        );
        assert!(!batched.contains_key(&baum));
    }

    #[test]
    fn corrupt_status_is_rejected_by_the_schema() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", Some(10), Status::Unknown, &[])
            .unwrap();
        assert!(
            conn.execute("UPDATE terms SET status = 99 WHERE text_lc = 'haus'", [])
                .is_err(),
            "CHECK constraint must reject invalid status values"
        );
        // Defensive decoding still surfaces a corrupt value if a legacy DB is
        // ever imported with check enforcement bypassed.
        conn.execute_batch(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE terms SET status = 99 WHERE text_lc = 'haus';
             PRAGMA ignore_check_constraints = OFF;",
        )
        .unwrap();
        assert!(TermRepo::new(&conn).find_by_lc("haus").is_err());
    }

    #[test]
    fn deleting_a_base_word_clears_the_forms_parent_source() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Form", "", "", None, Status::Unknown, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap().id;
        let form = repo.find_by_lc("form").unwrap().unwrap().id;
        repo.set_parent(form, haus, crate::models::ParentSource::Manual)
            .unwrap();
        repo.delete(haus).unwrap();
        let source: Option<String> = conn
            .query_row(
                "SELECT parent_source FROM terms WHERE id = ?1",
                [form],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(source, None);
    }
}
