//! Read-only compound-noun hints for the term panel.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;

use crate::models::{CompoundPart, Status};
use crate::repo::TermRepo;
use crate::text::compounds::{candidate_keys, is_compound_candidate, split_compound, PartMeta};

/// Looks for a 2+ part split of `surface` whose parts exist in Vocabulary.
///
/// The caller decides whether the word is still unknown. This function only
/// applies the cheap uppercase/length guards and queries the matching parts.
pub fn compound_hint(
    conn: &Connection,
    word_lc: &str,
    surface: &str,
) -> Result<Option<Vec<CompoundPart>>> {
    if !is_compound_candidate(surface) {
        return Ok(None);
    }
    let candidates = candidate_keys(word_lc);
    if candidates.is_empty() {
        return Ok(None);
    }

    let parts = TermRepo::new(conn).compound_parts(&candidates)?;
    if parts.is_empty() {
        return Ok(None);
    }
    let by_key: HashMap<&str, &CompoundPart> =
        parts.iter().map(|part| (part.key.as_str(), part)).collect();
    // Existing words with a known non-noun POS (adjectives/adverbs/verbs)
    // must not be presented as compound nouns.
    if by_key
        .get(word_lc)
        .and_then(|part| part.pos.as_deref())
        .is_some_and(|pos| {
            !pos.trim().is_empty() && !crate::text::compounds::is_noun_pos(Some(pos))
        })
    {
        return Ok(None);
    }
    let meta_of = |key: &str| {
        by_key.get(key).map(|part| PartMeta {
            known: matches!(part.status, Status::Known | Status::Learning),
            frequency_rank: part.frequency_rank,
            pos: part.pos.clone(),
        })
    };

    let Some(keys) = split_compound(word_lc, meta_of) else {
        return Ok(None);
    };
    let hint: Vec<CompoundPart> = keys
        .into_iter()
        .filter_map(|key| by_key.get(key.as_str()).map(|part| (*part).clone()))
        .collect();
    if hint.len() < 2 {
        return Ok(None);
    }
    Ok(Some(hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn finds_and_orders_stored_parts() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Bahn", "railway", "", Some(800), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Hof", "yard", "", Some(1_200), Status::Unknown, &[])
            .unwrap();

        let hint = compound_hint(&conn, "bahnhof", "Bahnhof").unwrap().unwrap();
        let texts: Vec<&str> = hint.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(texts, ["Bahn", "Hof"]);
        assert_eq!(hint[0].meaning, "railway");
    }

    #[test]
    fn splits_hyphenated_compounds() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Stunde", "hour", "", Some(300), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Blume", "flower", "", Some(2_000), Status::Unknown, &[])
            .unwrap();

        let hint = compound_hint(&conn, "stunden-blume", "Stunden-Blume")
            .unwrap()
            .unwrap();
        let texts: Vec<&str> = hint.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(texts, ["Stunde", "Blume"]);
    }

    #[test]
    fn splits_umlaut_compounds_and_blocks_non_noun_final_parts() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Gast", "guest", "", Some(500), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Buch", "book", "", Some(100), Status::Known, &[])
            .unwrap();
        let hint = compound_hint(&conn, "gästebuch", "Gästebuch")
            .unwrap()
            .expect("Gästebuch split");
        let texts: Vec<&str> = hint.iter().map(|part| part.text.as_str()).collect();
        assert_eq!(texts, ["Gast", "Buch"]);

        repo.upsert_seed("Kind", "child", "", Some(500), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("leicht", "easy", "", Some(800), Status::Known, &[])
            .unwrap();
        conn.execute("UPDATE terms SET pos = 'noun' WHERE text_lc = 'kind'", [])
            .unwrap();
        conn.execute(
            "UPDATE terms SET pos = 'adjective' WHERE text_lc = 'leicht'",
            [],
        )
        .unwrap();
        assert!(compound_hint(&conn, "kinderleicht", "Kinderleicht")
            .unwrap()
            .is_none());
    }

    #[test]
    fn skips_lowercase_surfaces() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Bahn", "", "", Some(800), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Hof", "", "", Some(1_200), Status::Unknown, &[])
            .unwrap();

        assert!(compound_hint(&conn, "bahnhof", "bahnhof")
            .unwrap()
            .is_none());
        assert!(compound_hint(&conn, "bahnhof", "Bahnhof")
            .unwrap()
            .is_some());
    }
}
