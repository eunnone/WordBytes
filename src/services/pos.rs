//! Normalizes the part of speech stored on vocabulary rows.
//!
//! The curated CSV `pos` attribute wins. Otherwise the dominant spaCy tag for
//! the term's surface or lemma is used.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;

use crate::models::Pos;

/// Bump when the sync logic itself changes (overrides, dominance rules).
const POS_SYNC_VERSION: &str = "v2";
const POS_STAMP_KEY: &str = "pos_sync_stamp";

/// Fills `terms.pos` for vocabulary rows whose POS is still unknown.
/// Returns the number of rows changed. Skipped entirely when the lemma
/// index and the curated `pos` attributes are unchanged since the last sync
/// (the stamp is persisted in app_meta), so startup stays O(1) in the
/// common case.
///
/// POS is part of a row's identity (see migration 0017), so once a row has
/// a POS it is never rewritten here: user data and the separation of
/// homographs like Essen/NOUN and essen/VERB must survive a re-scan. A row
/// is also left unknown if another row already holds the same (word, POS).
pub fn sync_term_positions(conn: &mut Connection) -> Result<usize> {
    let stamp_before = format!(
        "{POS_SYNC_VERSION}|{}",
        crate::repo::LemmaRepo::new(&*conn).index_stamp()?
    );
    if crate::repo::SettingsRepo::new(&*conn)
        .get_value(POS_STAMP_KEY)?
        .as_deref()
        == Some(stamp_before.as_str())
    {
        return Ok(0);
    }
    let mut attribute_pos: HashMap<i64, Pos> = HashMap::new();
    let pos_attributes = crate::repo::TermRepo::new(conn).attribute_rows("pos")?;
    for (term_id, value) in pos_attributes {
        if let Some(pos) = Pos::from_attribute(&value) {
            attribute_pos.insert(term_id, pos);
        }
    }

    let mut surface_pos: HashMap<String, HashMap<Pos, i64>> = HashMap::new();
    let mut lemma_pos: HashMap<String, HashMap<Pos, i64>> = HashMap::new();
    for (surface, lemma, tag, hits) in crate::repo::LemmaRepo::new(conn).pos_rows()? {
        let Some(pos) = tag.as_deref().and_then(Pos::from_tag) else {
            continue;
        };
        add_hits(surface_pos.entry(surface).or_default(), pos, hits);
        add_hits(lemma_pos.entry(lemma).or_default(), pos, hits);
    }

    let terms = crate::repo::TermRepo::new(conn).all_term_refs_with_parent()?;
    let mut parents: HashMap<i64, Option<i64>> = HashMap::new();
    let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut effective: HashMap<i64, Option<Pos>> = HashMap::new();
    let mut occupied: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    for (id, key, pos, parent_id) in &terms {
        parents.insert(*id, *parent_id);
        if let Some(parent_id) = parent_id {
            children.entry(*parent_id).or_default().push(*id);
        }
        let current = pos
            .as_deref()
            .and_then(|value| Pos::from_key(value).or_else(|| Pos::from_attribute(value)));
        if let Some(pos) = current {
            occupied.insert((key.clone(), pos.key().to_string()));
        }
        effective.insert(*id, current);
    }
    let mut updates: Vec<(i64, Option<String>)> = Vec::new();
    for (id, key, current, _parent_id) in &terms {
        // Write-once: an existing POS belongs to the row's identity.
        if current.as_deref().is_some_and(|value| !value.trim().is_empty()) {
            continue;
        }
        let pos = pos_override(key)
            .or_else(|| attribute_pos.get(id).copied())
            .or_else(|| dominant(surface_pos.get(key)))
            .or_else(|| dominant(lemma_pos.get(key)));
        let Some(pos) = pos else {
            continue;
        };
        let value = pos.key().to_string();
        if !occupied.insert((key.clone(), value.clone())) {
            continue;
        }
        // A synced POS must not contradict an already known POS on a linked
        // family member (stored or accepted earlier in this sync).
        let tag = crate::text::pos_key_to_tag(pos.key()).unwrap_or("");
        let mut compatible = true;
        if let Some(Some(parent_id)) = parents.get(id) {
            if let Some(Some(relative)) = effective.get(parent_id) {
                compatible = crate::text::pos_matches_key_tag(relative.key(), tag);
            }
        }
        if compatible {
            if let Some(child_ids) = children.get(id) {
                for child_id in child_ids {
                    if let Some(Some(relative)) = effective.get(child_id) {
                        if !crate::text::pos_matches_key_tag(relative.key(), tag) {
                            compatible = false;
                            break;
                        }
                    }
                }
            }
        }
        if !compatible {
            // Release the reservation so another row can still use the pair.
            occupied.remove(&(key.clone(), value.clone()));
            continue;
        }
        effective.insert(*id, Some(pos));
        updates.push((*id, Some(value)));
    }
    let changed = crate::repo::terms::apply_position_updates(conn, &updates)?;
    if changed > 0 {
        crate::services::library_stats::mark_all_texts_dirty(conn, true, false)?;
    }
    // The stamp includes term rows and their POS, so it must be recomputed
    // after this sync's writes.
    let stamp_after = format!(
        "{POS_SYNC_VERSION}|{}",
        crate::repo::LemmaRepo::new(&*conn).index_stamp()?
    );
    crate::repo::SettingsRepo::new(&*conn).set_value(POS_STAMP_KEY, &stamp_after)?;
    Ok(changed)
}

/// Conservative manual corrections for the small POS categories where the
/// CSV `num` attribute or a noisy spaCy span is clearly wrong. Only words that
/// are unambiguous belong here.
fn pos_override(key: &str) -> Option<Pos> {
    match key {
        // "num"/numeral CSV values that are ordinary nouns or adverbs.
        "establishment" | "facts" | "parlamentarismus" | "producer" | "proxy" | "racer"
        | "reiser" | "sinus" | "skater" | "supplement" | "surprise" | "fünfer" | "sechziger"
        | "fünfziger" | "dutzend" => Some(Pos::Noun),
        "zurueck" | "retour" => Some(Pos::Adverb),
        // Numeral adverbs, not cardinal numbers.
        "zweimal" | "dreimal" | "fünfmal" | "sechsmal" | "hundertmal" | "siebenmal" | "achtmal"
        | "tausendmal" | "drittens" | "tausendfach" => Some(Pos::Adverb),
        // DET/PRON false positives from spaCy.
        "wildfremd" | "stockfinster" | "stockfinsterer" | "wildfremden" | "nebligen"
        | "erfahrenem" | "komplexere" | "mittlerem" => Some(Pos::Adjective),
        "ruhiges" | "entschlossener" => Some(Pos::Adjective),
        "mittler" => Some(Pos::Noun),
        "einmachen" => Some(Pos::Verb),
        "lichterloh" | "öfteren" => Some(Pos::Adverb),
        "ges" => Some(Pos::Other),
        // Preposition false positives.
        "tipptopp" => Some(Pos::Adjective),
        "net" | "ne" => Some(Pos::Particle),
        // Curated conjunction that behaves as an adverb.
        "auch" => Some(Pos::Adverb),
        // Foreign/X entries with a clear class.
        "homo" | "gros" | "ps" | "infant" | "persons" | "temperature" | "athletes" | "screens" => {
            Some(Pos::Noun)
        }
        "adult" | "rezeptfreies" => Some(Pos::Adjective),
        "weisst" => Some(Pos::Verb),
        "tu" | "em" => Some(Pos::ProperNoun),
        _ => None,
    }
}

fn add_hits(counts: &mut HashMap<Pos, i64>, pos: Pos, hits: i64) {
    *counts.entry(pos).or_default() += hits;
}

fn dominant(counts: Option<&HashMap<Pos, i64>>) -> Option<Pos> {
    let counts = counts?;
    let mut ranked: Vec<(Pos, i64)> = counts.iter().map(|(pos, hits)| (*pos, *hits)).collect();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.key().cmp(right.0.key())));
    let (best_pos, best_hits) = *ranked.first()?;
    let runner_up = ranked.get(1).map(|(_, hits)| *hits).unwrap_or(0);
    // Require a clear majority; a near tie (e.g. 50.1% vs 49.9%) is not
    // enough evidence to lock a word's POS identity.
    (best_hits >= runner_up.saturating_mul(2)).then_some(best_pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Status;
    use crate::repo::TermRepo;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    fn seed(conn: &rusqlite::Connection, text: &str) -> i64 {
        TermRepo::new(conn)
            .upsert_seed(text, "", "", None, Status::Unknown, &[])
            .unwrap();
        conn.query_row(
            "SELECT id FROM terms WHERE text_lc = ?1",
            [text.to_lowercase()],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn second_sync_without_index_changes_is_skipped() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        sync_term_positions(&mut conn).unwrap();
        let stamp = crate::repo::SettingsRepo::new(&conn)
            .get_value("pos_sync_stamp")
            .unwrap();
        assert!(stamp.is_some(), "stamp must be stored after first sync");
        assert_eq!(sync_term_positions(&mut conn).unwrap(), 0);
    }

    #[test]
    fn curated_pos_wins_and_spacy_is_the_fallback() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus");
        let haeuser = seed(&conn, "Häuser");
        let gehen = seed(&conn, "gehen");
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'pos', 'noun')",
            [haus],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('häuser', 'haus', 'Haus', 'NOUN', 9, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('gehen', 'gehen', 'gehen', 'VERB', 4, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        assert_eq!(sync_term_positions(&mut conn).unwrap(), 3);
        let pos = |id: i64| -> Option<String> {
            conn.query_row("SELECT pos FROM terms WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(pos(haus).as_deref(), Some("noun"));
        assert_eq!(pos(haeuser).as_deref(), Some("noun"));
        assert_eq!(pos(gehen).as_deref(), Some("verb"));
        // A second run changes nothing.
        assert_eq!(sync_term_positions(&mut conn).unwrap(), 0);
    }

    #[test]
    fn ambiguous_spacy_evidence_leaves_pos_unknown() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let word = seed(&conn, "Band");
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('band', 'band', 'Band', 'NOUN', 5, '2026-01-01T00:00:00Z'),
                    ('band', 'band', 'band', 'VERB', 4, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        sync_term_positions(&mut conn).unwrap();
        let pos: String = conn
            .query_row("SELECT pos FROM terms WHERE id = ?1", [word], |row| row.get(0))
            .unwrap();
        assert_eq!(pos, "", "a 5 vs 4 split must not lock a POS identity");
    }

    #[test]
    fn stamp_tracks_curated_pos_values_not_just_row_ids() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus");
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'pos', 'noun')",
            [haus],
        )
        .unwrap();
        let before = crate::repo::LemmaRepo::new(&conn).index_stamp().unwrap();
        conn.execute(
            "UPDATE term_attributes SET value = 'verb' WHERE term_id = ?1 AND key = 'pos'",
            [haus],
        )
        .unwrap();
        let after = crate::repo::LemmaRepo::new(&conn).index_stamp().unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn sync_does_not_assign_a_pos_that_contradicts_a_linked_parent() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus");
        let haeuser = seed(&conn, "Häuser");
        conn.execute("UPDATE terms SET pos = 'noun' WHERE id = ?1", [haus])
            .unwrap();
        crate::services::families::link_parent(
            &conn,
            haeuser,
            haus,
            crate::models::ParentSource::Auto,
        )
        .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('häuser', 'haus', 'Haus', 'VERB', 10, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        sync_term_positions(&mut conn).unwrap();
        let form_pos: String = conn
            .query_row("SELECT pos FROM terms WHERE id = ?1", [haeuser], |row| row.get(0))
            .unwrap();
        assert_eq!(form_pos, "", "a verb sync must not contradict the noun parent");
    }

    #[test]
    fn small_category_overrides_win() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let zurueck = seed(&conn, "zurueck");
        let auch = seed(&conn, "auch");
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'pos', 'numeral')",
            [zurueck],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'pos', 'conjunction')",
            [auch],
        )
        .unwrap();
        sync_term_positions(&mut conn).unwrap();
        let pos = |id: i64| -> Option<String> {
            conn.query_row("SELECT pos FROM terms WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(pos(zurueck).as_deref(), Some("adverb"));
        assert_eq!(pos(auch).as_deref(), Some("adverb"));
        assert_eq!(pos_override("fünfer"), Some(Pos::Noun));
        assert_eq!(pos_override("fünfziger"), Some(Pos::Noun));
        assert_eq!(pos_override("fünfmal"), Some(Pos::Adverb));
        assert_eq!(pos_override("öfteren"), Some(Pos::Adverb));
    }
}
