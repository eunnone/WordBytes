//! Word families: base word, forms, shared status and links.

use std::collections::HashSet;

use anyhow::Result;

use crate::models::{ParentSource, Status};
use crate::repo::TermRepo;
use crate::text::{normalize_key, normalize_text};

/// Validation errors when linking manually. The web layer maps each
/// variant to a localized message.
#[derive(Debug, thiserror::Error)]
pub enum LinkError {
    #[error("empty parent word")]
    EmptyParent,
    #[error("term not found")]
    TermNotFound,
    #[error("parent term not found")]
    ParentNotFound,
    #[error("a term cannot be its own parent")]
    SelfParent,
    #[error("parent term is itself a form")]
    ParentIsForm,
    #[error("term already has forms")]
    TermHasChildren,
    #[error(transparent)]
    Db(#[from] crate::db::DbError),
}

/// Sets a status directly for the whole family of the vocabulary item.
pub fn set_status(conn: &rusqlite::Connection, term_id: i64, status: Status) -> Result<usize> {
    let repo = TermRepo::new(conn);
    let Some(root) = repo.family_root(term_id)? else {
        return Ok(0);
    };
    let changed = repo.set_family_status(root, status)?;
    if changed > 0 {
        crate::services::library_stats::mark_family_dirty(conn, root, true, false)?;
    }
    Ok(changed)
}

/// Stores the family's meaning and example sentence on its base word and
/// clears the forms' copies, so editing any family member updates all.
/// Returns false when the term does not exist.
pub fn set_family_texts(
    conn: &rusqlite::Connection,
    term_id: i64,
    meaning: &str,
    example_sentence: &str,
) -> Result<bool> {
    let repo = TermRepo::new(conn);
    let Some(root) = repo.family_root(term_id)? else {
        return Ok(false);
    };
    repo.set_family_texts(root, meaning, example_sentence)?;
    Ok(true)
}

/// Resolves existing term IDs to their unique family roots, preserving first
/// occurrence order.
fn unique_family_roots(conn: &rusqlite::Connection, ids: &[i64]) -> Result<Vec<i64>> {
    let roots_by_id = TermRepo::new(conn).family_roots_for_ids(ids)?;
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    for id in ids {
        if let Some(root) = roots_by_id.get(id).copied() {
            if seen.insert(root) {
                roots.push(root);
            }
        }
    }
    Ok(roots)
}

/// Sets a status for the families of all given vocabulary items.
pub fn set_status_for_ids(
    conn: &rusqlite::Connection,
    ids: &[i64],
    status: Status,
) -> Result<usize> {
    let roots = unique_family_roots(conn, ids)?;
    let changed = TermRepo::new(conn).set_family_status_for_roots(&roots, status)?;
    if changed > 0 {
        crate::services::library_stats::mark_families_dirty(conn, &roots, true, false)?;
    }
    Ok(changed)
}

/// Captures the current family status of every given term's family root,
/// deduplicated by root. Pair with `HistoryRepo::record` before a status
/// change so it can be undone.
pub fn snapshot_statuses(conn: &rusqlite::Connection, ids: &[i64]) -> Result<Vec<(i64, Status)>> {
    let repo = TermRepo::new(conn);
    let roots = unique_family_roots(conn, ids)?;
    let maxes = repo.family_max_statuses(&roots)?;
    Ok(roots
        .into_iter()
        .map(|root| (root, maxes.get(&root).copied().unwrap_or(Status::Unknown)))
        .collect())
}

/// One family member whose status was restored by an undo, with the
/// status it had immediately before the undo (`was_status`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredTerm {
    pub id: i64,
    pub key: String,
    pub status: Status,
    pub was_status: Status,
}

/// Restores the statuses recorded by the most recent history entry and
/// deletes that entry. Returns every restored family member (empty when
/// there was nothing to undo).
pub fn undo_last_status_change_detailed(conn: &rusqlite::Connection) -> Result<Vec<RestoredTerm>> {
    let tx = conn.unchecked_transaction()?;
    let repo = TermRepo::new(&tx);
    let Some(entry) = crate::repo::HistoryRepo::new(&tx).latest()? else {
        return Ok(Vec::new());
    };
    let mut family_ids = Vec::new();
    let mut seen = HashSet::new();
    for (root, _) in &entry.entries {
        for id in repo.family_ids(*root)? {
            if seen.insert(id) {
                family_ids.push(id);
            }
        }
    }
    let before: std::collections::HashMap<i64, Status> = repo
        .find_by_ids(&family_ids)?
        .into_iter()
        .map(|term| (term.id, term.status))
        .collect();
    let mut roots_by_previous: std::collections::HashMap<i32, Vec<i64>> =
        std::collections::HashMap::new();
    for (root, previous) in &entry.entries {
        roots_by_previous
            .entry(previous.as_i32())
            .or_default()
            .push(*root);
    }
    let mut restored_roots = Vec::new();
    for (value, roots) in roots_by_previous {
        let previous = Status::from_i32(value).unwrap_or(Status::Unknown);
        repo.set_family_status_for_roots(&roots, previous)?;
        restored_roots.extend(roots);
    }
    if !restored_roots.is_empty() {
        crate::services::library_stats::mark_families_dirty(&tx, &restored_roots, true, false)?;
    }
    let refreshed: std::collections::HashMap<i64, crate::models::Term> = repo
        .find_by_ids(&family_ids)?
        .into_iter()
        .map(|term| (term.id, term))
        .collect();
    let mut restored = Vec::new();
    for id in &family_ids {
        let Some(term) = refreshed.get(id) else {
            continue;
        };
        let was_status = before.get(&term.id).copied().unwrap_or(term.status);
        restored.push(RestoredTerm {
            id: term.id,
            key: term.text_lc.clone(),
            status: term.status,
            was_status,
        });
    }
    crate::repo::HistoryRepo::new(&tx).delete(entry.id)?;
    tx.commit()?;
    Ok(restored)
}

/// Restores the statuses recorded by the most recent history entry and
/// deletes that entry. Returns whether anything was undone.
pub fn undo_last_status_change(conn: &rusqlite::Connection) -> Result<bool> {
    Ok(!undo_last_status_change_detailed(conn)?.is_empty())
}

/// Marks families as known whose current status is unknown.
/// Vocabulary with status Learning, Known or Ignored stays unchanged.
pub fn mark_keys_known(conn: &rusqlite::Connection, keys: &[String]) -> Result<usize> {
    // Own the transaction when called on a bare connection; callers that
    // already hold one (e.g. page completion) keep using theirs.
    let tx = if conn.is_autocommit() {
        Some(conn.unchecked_transaction()?)
    } else {
        None
    };
    let active: &rusqlite::Connection = match &tx {
        Some(tx) => tx,
        None => conn,
    };
    let repo = TermRepo::new(active);
    let mut changed = 0;
    let mut seen = HashSet::new();
    for key in keys {
        let Some(term) = repo.find_by_lc(key)? else {
            continue;
        };
        let Some(root) = repo.family_root(term.id)? else {
            continue;
        };
        if !seen.insert(root) {
            continue;
        }
        if repo.family_max_status(root)? == Some(Status::Unknown) {
            let changed_here = repo.set_family_status(root, Status::Known)?;
            changed += changed_here;
            if changed_here > 0 {
                crate::services::library_stats::mark_family_dirty(active, root, true, false)?;
            }
        }
    }
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(changed)
}

/// Marks the families of the given vocabulary rows as known when their
/// current status is unknown. Like [`mark_keys_known`] but by row id, so
/// the reader can resolve one sense of a homograph before marking.
pub fn mark_terms_known(conn: &rusqlite::Connection, term_ids: &[i64]) -> Result<usize> {
    let tx = if conn.is_autocommit() {
        Some(conn.unchecked_transaction()?)
    } else {
        None
    };
    let active: &rusqlite::Connection = match &tx {
        Some(tx) => tx,
        None => conn,
    };
    let repo = TermRepo::new(active);
    let mut changed = 0;
    let mut seen = HashSet::new();
    for id in term_ids {
        let Some(root) = repo.family_root(*id)? else {
            continue;
        };
        if !seen.insert(root) {
            continue;
        }
        if repo.family_max_status(root)? == Some(Status::Unknown) {
            let changed_here = repo.set_family_status(root, Status::Known)?;
            changed += changed_here;
            if changed_here > 0 {
                crate::services::library_stats::mark_family_dirty(active, root, true, false)?;
            }
        }
    }
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(changed)
}

/// Links a vocabulary item to a base word and syncs the family status.
pub fn link_parent(
    conn: &rusqlite::Connection,
    term_id: i64,
    parent_id: i64,
    source: ParentSource,
) -> Result<(), LinkError> {
    if term_id == parent_id {
        return Err(LinkError::SelfParent);
    }
    let repo = TermRepo::new(conn);
    let term = repo
        .find_by_ids(&[term_id])?
        .into_iter()
        .next()
        .ok_or(LinkError::TermNotFound)?;
    let parent = repo
        .find_by_ids(&[parent_id])?
        .into_iter()
        .next()
        .ok_or(LinkError::ParentNotFound)?;
    if parent.parent_id.is_some() {
        return Err(LinkError::ParentIsForm);
    }
    if repo.child_count(term_id)? > 0 {
        return Err(LinkError::TermHasChildren);
    }

    let status = repo
        .family_max_status(parent_id)?
        .unwrap_or(Status::Unknown)
        .merge(term.status);
    let old_parent = term.parent_id;
    repo.set_parent(term_id, parent_id, source)?;
    repo.set_family_status(parent_id, status)?;
    crate::services::library_stats::mark_family_dirty(conn, parent_id, true, true).map_err(
        |error| LinkError::Db(crate::db::DbError::Message(format!("{error:#}"))),
    )?;
    if let Some(old_parent) = old_parent {
        if old_parent != parent_id {
            crate::services::library_stats::mark_family_dirty(conn, old_parent, true, true)
                .map_err(|error| {
                    LinkError::Db(crate::db::DbError::Message(format!("{error:#}")))
                })?;
        }
    }
    // Base always wins: keep the base's texts where it has them, otherwise
    // promote the form's texts to the base and clear the form's copies.
    let meaning = if parent.meaning.trim().is_empty() {
        term.meaning.as_str()
    } else {
        parent.meaning.as_str()
    };
    let example = if parent.example_sentence.trim().is_empty() {
        term.example_sentence.as_str()
    } else {
        parent.example_sentence.as_str()
    };
    repo.set_family_texts(parent_id, meaning, example)?;
    Ok(())
}

/// Links manually via an entered base word text. If the
/// base word is missing, it is created with the form's status.
pub fn link_manual(
    conn: &rusqlite::Connection,
    term_id: i64,
    parent_text: &str,
) -> Result<i64, LinkError> {
    let display = normalize_text(parent_text);
    let key = normalize_key(parent_text);
    if key.is_empty() {
        return Err(LinkError::EmptyParent);
    }
    let repo = TermRepo::new(conn);
    let term = repo
        .find_by_ids(&[term_id])?
        .into_iter()
        .next()
        .ok_or(LinkError::TermNotFound)?;
    if term.text_lc == key {
        return Err(LinkError::SelfParent);
    }
    let parent = match repo.find_by_lc(&key)? {
        Some(parent) => parent,
        None => {
            repo.upsert_seed(&display, "", "", None, term.status, &[])?;
            repo.find_by_lc(&key)?.ok_or(LinkError::ParentNotFound)?
        }
    };
    link_parent(conn, term_id, parent.id, ParentSource::Manual)?;
    Ok(parent.id)
}

/// Removes the base word link.
pub fn detach(conn: &rusqlite::Connection, term_id: i64) -> Result<()> {
    let repo = TermRepo::new(conn);
    let old_parent = repo
        .find_by_ids(&[term_id])?
        .into_iter()
        .next()
        .and_then(|term| term.parent_id);
    repo.clear_parent(term_id)?;
    crate::services::library_stats::mark_family_dirty(conn, term_id, true, true)?;
    if let Some(parent_id) = old_parent {
        crate::services::library_stats::mark_family_dirty(conn, parent_id, true, true)?;
    }
    Ok(())
}

/// Links a newly created vocabulary item automatically via the lemma index.
pub fn auto_link(conn: &rusqlite::Connection, term_id: i64) -> Result<Option<i64>> {
    let repo = TermRepo::new(conn);
    let Some(term) = repo.find_by_ids(&[term_id])?.into_iter().next() else {
        return Ok(None);
    };
    if term.parent_id.is_some() || repo.child_count(term_id)? > 0 {
        return Ok(None);
    }
    let term_pos: Option<String> = match term.pos.clone().filter(|value| !value.trim().is_empty()) {
        Some(pos) => Some(pos),
        None => TermRepo::new(conn).attribute_value(term.id, "pos")?,
    };
    let entries = crate::repo::LemmaRepo::new(conn).all_for_surface(&term.text_lc)?;
    let candidates: Vec<crate::text::LemmaCandidate> = entries
        .iter()
        .map(|entry| crate::text::LemmaCandidate {
            surface_key: entry.surface_key.clone(),
            lemma_key: entry.lemma_key.clone(),
            lemma_display: entry.lemma_display.clone(),
            pos: entry.pos.clone(),
            hits: entry.hits,
        })
        .collect();
    let decision = crate::text::decide_candidate(term_pos.as_deref(), &term.text_lc, &candidates);
    if decision.reason != crate::text::LinkReason::Linked {
        return Ok(None);
    }
    let Some(candidate) = decision.candidate else {
        return Ok(None);
    };
    let lemma_key = candidate.lemma_key.clone();
    if lemma_key == term.text_lc {
        return Ok(None);
    }

    // Prefer the base word with the same part of speech so a verb form
    // links to the verb sense (essen) and not the noun homograph (Essen).
    let Some(parent) = repo.find_base_for_auto(&lemma_key, candidate.pos.as_deref())? else {
        return Ok(None);
    };
    if parent.id == term_id || parent.parent_id.is_some() {
        return Ok(None);
    }
    if !crate::services::lemmas::constrain_unknown_pos(conn, &term, candidate.pos.as_deref())
        || !crate::services::lemmas::constrain_unknown_pos(conn, &parent, candidate.pos.as_deref())
    {
        return Ok(None);
    }
    if link_parent(conn, term_id, parent.id, ParentSource::Auto).is_err() {
        return Ok(None);
    }
    Ok(Some(parent.id))
}

/// Restores the family status invariant after an import. Only members whose
/// status actually differs are updated, so consistent families keep their
/// `updated_at` timestamps.
pub fn normalize_families(conn: &rusqlite::Connection) -> Result<usize> {
    let repo = TermRepo::new(conn);
    let roots = repo.multi_member_family_roots()?;
    let maxes = repo.family_max_statuses(&roots)?;
    let mut changed = 0;
    for root in roots {
        if let Some(max) = maxes.get(&root).copied() {
            let changed_here = repo.sync_family_status(root, max)?;
            if changed_here > 0 {
                changed += changed_here;
                crate::services::library_stats::mark_family_dirty(conn, root, true, false)?;
            }
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::TermRepo;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    fn seed(conn: &rusqlite::Connection, text: &str, status: Status) -> i64 {
        let repo = TermRepo::new(conn);
        repo.upsert_seed(text, "", "", None, status, &[]).unwrap();
        repo.find_by_lc(text).unwrap().unwrap().id
    }

    #[test]
    fn linking_promotes_family_and_direct_change_downgrades() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "Häuser", Status::Known);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Known
        );
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().status,
            Status::Known
        );

        set_status(&conn, haus, Status::Ignored).unwrap();
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Ignored
        );
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().status,
            Status::Ignored
        );
    }

    #[test]
    fn family_texts_live_on_the_base_and_clear_the_forms() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "breit",
            "broad",
            "Base example.",
            None,
            Status::Unknown,
            &[],
        )
        .unwrap();
        repo.upsert_seed("Breite", "own", "Own example.", None, Status::Unknown, &[])
            .unwrap();
        let breit = repo.find_by_lc("breit").unwrap().unwrap();
        let breite = repo.find_by_lc("breite").unwrap().unwrap();

        // Linking: the base's texts win and the form's copies are cleared.
        link_parent(&conn, breite.id, breit.id, ParentSource::Manual).unwrap();
        let base = repo.find_by_lc("breit").unwrap().unwrap();
        let form = repo.find_by_lc("breite").unwrap().unwrap();
        assert_eq!(base.meaning, "broad");
        assert_eq!(base.example_sentence, "Base example.");
        assert_eq!(form.meaning, "");
        assert_eq!(form.example_sentence, "");

        // Editing via a form writes through to the base.
        set_family_texts(&conn, breite.id, "wide", "New example.").unwrap();
        let base = repo.find_by_lc("breit").unwrap().unwrap();
        let form = repo.find_by_lc("breite").unwrap().unwrap();
        assert_eq!(base.meaning, "wide");
        assert_eq!(base.example_sentence, "New example.");
        assert_eq!(form.meaning, "");
        assert_eq!(form.example_sentence, "");
    }

    #[test]
    fn linking_siblings_uses_the_highest_status() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "Häuser", Status::Learning);
        let hauses = seed(&conn, "Hauses", Status::Unknown);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        link_parent(&conn, hauses, haus, ParentSource::Manual).unwrap();
        let repo = TermRepo::new(&conn);
        for word in ["haus", "häuser", "hauses"] {
            assert_eq!(
                repo.find_by_lc(word).unwrap().unwrap().status,
                Status::Learning,
                "{word}"
            );
        }
    }

    #[test]
    fn parent_must_be_a_base_and_term_must_not_have_children() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "Häuser", Status::Unknown);
        let auto = seed(&conn, "Auto", Status::Unknown);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();

        assert!(matches!(
            link_parent(&conn, auto, haeuser, ParentSource::Manual),
            Err(LinkError::ParentIsForm)
        ));
        assert!(matches!(
            link_parent(&conn, haus, auto, ParentSource::Manual),
            Err(LinkError::TermHasChildren)
        ));
        assert!(matches!(
            link_parent(&conn, haus, haus, ParentSource::Manual),
            Err(LinkError::SelfParent)
        ));
    }

    #[test]
    fn detach_keeps_the_current_status() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Known);
        let haeuser = seed(&conn, "Häuser", Status::Unknown);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        detach(&conn, haeuser).unwrap();
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().status,
            Status::Known
        );
        assert_eq!(repo.find_by_lc("häuser").unwrap().unwrap().parent_id, None);
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Known
        );
    }

    #[test]
    fn mark_keys_known_only_touches_unknown_families() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "Häuser", Status::Unknown);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        let keys = vec!["haus".to_string(), "häuser".to_string()];
        assert_eq!(mark_keys_known(&conn, &keys).unwrap(), 2);

        set_status(&conn, haus, Status::Learning).unwrap();
        assert_eq!(mark_keys_known(&conn, &keys).unwrap(), 0);
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("haus")
                .unwrap()
                .unwrap()
                .status,
            Status::Learning
        );
    }

    #[test]
    fn auto_link_uses_index_and_an_existing_base() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('häuser', 'haus', 'Haus', 'NOUN', 4, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let base = seed(&conn, "Haus", Status::Known);
        let haeuser = seed(&conn, "Häuser", Status::Known);
        let parent = auto_link(&conn, haeuser).unwrap().unwrap();
        let repo = TermRepo::new(&conn);
        assert_eq!(parent, base);
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().parent_id,
            Some(base)
        );
    }

    #[test]
    fn auto_link_uses_the_synced_term_pos_column() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let frage = seed(&conn, "Frage", Status::Unknown);
        conn.execute("UPDATE terms SET pos = 'noun' WHERE id = ?1", [frage])
            .unwrap();
        let fragen = seed(&conn, "fragen", Status::Unknown);
        conn.execute("UPDATE terms SET pos = 'verb' WHERE id = ?1", [fragen])
            .unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('fragen', 'frage', 'Frage', 'NOUN', 10, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(auto_link(&conn, fragen).unwrap().is_none());
        let repo = TermRepo::new(&conn);
        assert_eq!(repo.find_by_lc("fragen").unwrap().unwrap().parent_id, None);
    }

    #[test]
    fn auto_link_does_not_create_a_missing_base() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        conn.execute(
            "INSERT INTO lemma_index
                (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES ('häuser', 'haus', 'Haus', 'NOUN', 4, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let haeuser = seed(&conn, "Häuser", Status::Known);
        assert!(auto_link(&conn, haeuser).unwrap().is_none());
        let repo = TermRepo::new(&conn);
        assert!(repo.find_by_lc("haus").unwrap().is_none());
        assert_eq!(repo.find_by_lc("häuser").unwrap().unwrap().parent_id, None);
    }

    #[test]
    fn normalize_families_repairs_divergent_statuses() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "Häuser", Status::Unknown);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        conn.execute("UPDATE terms SET status = 2 WHERE text_lc = 'häuser'", [])
            .unwrap();
        normalize_families(&conn).unwrap();
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("haus").unwrap().unwrap().status,
            Status::Known
        );
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().status,
            Status::Known
        );
    }
    #[test]
    fn normalize_families_preserves_updated_at_for_consistent_rows() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "H?user", Status::Unknown);
        link_parent(&conn, haeuser, haus, ParentSource::Manual).unwrap();
        conn.execute(
            "UPDATE terms SET updated_at = '2026-01-01T00:00:00Z' WHERE id IN (?1, ?2)",
            [haus, haeuser],
        )
        .unwrap();
        // Simulate a stale/divergent child with a known status.
        conn.execute(
            "UPDATE terms SET status = 2, updated_at = '2026-02-01T00:00:00Z' WHERE id = ?1",
            [haeuser],
        )
        .unwrap();

        assert_eq!(normalize_families(&conn).unwrap(), 1);
        let repo = TermRepo::new(&conn);
        let base = repo.find_by_lc("haus").unwrap().unwrap();
        let form = repo.find_by_lc("h?user").unwrap().unwrap();
        assert_eq!(base.status, Status::Known);
        assert_eq!(form.status, Status::Known);
        assert_ne!(base_updated_at(&conn, haus), "2026-01-01T00:00:00Z");
        assert_eq!(form_updated_at(&conn, haeuser), "2026-02-01T00:00:00Z");

        let base_after = base_updated_at(&conn, haus);
        let form_after = form_updated_at(&conn, haeuser);
        assert_eq!(normalize_families(&conn).unwrap(), 0);
        assert_eq!(base_updated_at(&conn, haus), base_after);
        assert_eq!(form_updated_at(&conn, haeuser), form_after);
    }

    fn base_updated_at(conn: &rusqlite::Connection, id: i64) -> String {
        conn.query_row("SELECT updated_at FROM terms WHERE id = ?1", [id], |r| r.get(0))
            .unwrap()
    }

    fn form_updated_at(conn: &rusqlite::Connection, id: i64) -> String {
        base_updated_at(conn, id)
    }

    #[test]
    fn batch_family_operations_handle_large_id_lists() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let mut base_ids = Vec::new();
        let mut all_ids = Vec::new();
        {
            let tx = conn.unchecked_transaction().unwrap();
            let now = "2026-01-01T00:00:00Z";
            {
                let mut stmt = tx
                    .prepare(
                        "INSERT INTO terms
                            (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                         VALUES (?1, ?2, '', '', '', NULL, 0, ?3, ?3)",
                    )
                    .unwrap();
                for index in 0..600 {
                    let base_text = format!("basis{index}");
                    stmt.execute(rusqlite::params![&base_text, &base_text, now]).unwrap();
                    let base_id = tx.last_insert_rowid();
                    let form_text = format!("form{index}");
                    tx.execute(
                        "INSERT INTO terms
                            (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, parent_id, created_at, updated_at)
                         VALUES (?1, ?2, '', '', '', NULL, 0, ?3, ?4, ?4)",
                        rusqlite::params![&form_text, &form_text, base_id, now],
                    )
                    .unwrap();
                    let form_id = tx.last_insert_rowid();
                    base_ids.push(base_id);
                    all_ids.push(form_id);
                }
            }
            tx.execute(
                "INSERT INTO terms
                    (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                 VALUES ('unberuehrt', 'unberuehrt', '', '', '', NULL, 0, ?1, ?1)",
                [now],
            )
            .unwrap();
            tx.commit().unwrap();
        }

        let mut ids = base_ids.clone();
        ids.extend(all_ids.iter().copied());
        let snapshot = snapshot_statuses(&conn, &ids).unwrap();
        assert_eq!(snapshot.len(), 600);
        assert!(snapshot.iter().all(|(_, status)| *status == Status::Unknown));
        assert_eq!(set_status_for_ids(&conn, &ids, Status::Known).unwrap(), 1_200);
        let snapshot = snapshot_statuses(&conn, &ids).unwrap();
        assert!(snapshot.iter().all(|(_, status)| *status == Status::Known));

        let untouched = TermRepo::new(&conn)
            .find_by_lc("unberuehrt")
            .unwrap()
            .unwrap();
        assert_eq!(untouched.status, Status::Unknown, "outside ids must stay untouched");
    }

}
