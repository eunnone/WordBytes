//! Creates missing form rows for book words whose base form is already in
//! the vocabulary and links them (`populate_forms`). Split out of
//! `lemmas/mod.rs`; the scan orchestration and index application stay
//! there and call into this module.

use std::collections::{HashMap, HashSet};

use crate::models::{ParentSource, Term};
use crate::repo::lemmas::LemmaIndexEntry;
use crate::repo::TermRepo;
use crate::services::{families, ServiceError, ServiceResult};
use crate::text::{decide_candidate, pos_matches_key_tag, LinkReason};

use super::{constrain_unknown_pos, lemma_candidates, normalize_pos_tag, PopulateSummary};
/// Checks whether a form/index POS tag may belong to this base. A known base
/// POS must be compatible; an unknown base POS is accepted provisionally.
fn base_matches_form_pos(base: &Term, form_pos: Option<&str>) -> bool {
    match base
        .pos
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(base_pos) => form_pos
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .is_some_and(|tag| pos_matches_key_tag(base_pos, tag)),
        None => true,
    }
}

/// Creates missing form rows for book words whose base form already
/// exists and links them. This is the default run: every word with
/// an existing base form becomes a form; words without a base form stay in
/// the index. Uses the same strict decision core as `apply_index` and
/// `auto_link`.
pub fn populate_forms(conn: &rusqlite::Connection) -> ServiceResult<PopulateSummary> {
    let repo = TermRepo::new(conn);
    // Existing rows are matched by (key, POS): a noun form does not block
    // creating the verb sense of the same spelling. An existing row with
    // unknown POS is left for `apply_index` instead of guessing its POS.
    let mut existing_exact: HashSet<(String, String)> = HashSet::new();
    let mut existing_unknown: HashSet<String> = HashSet::new();
    for (_, key, pos) in repo.all_term_refs()? {
        match pos.filter(|value| !value.is_empty()) {
            Some(pos) => {
                existing_exact.insert((key, crate::repo::terms::normalize_pos_key(&pos)));
            }
            None => {
                existing_unknown.insert(key);
            }
        }
    }

    let base_terms = repo.all_base_terms()?;
    let bases_by_id: HashMap<i64, &Term> =
        base_terms.iter().map(|term| (term.id, term)).collect();
    let mut bases_by_key: HashMap<&str, Vec<&Term>> = HashMap::new();
    for term in &base_terms {
        bases_by_key
            .entry(term.text_lc.as_str())
            .or_default()
            .push(term);
    }
    let form_parents = repo.form_parent_ids_by_pos()?;

    // Resolves the base for a lemma and index POS. An exact compatible base
    // wins, then an unknown-POS legacy base, then an existing form's parent
    // (e.g. erobert -> erobern). A known incompatible base is never used.
    let resolve_base = |lemma_key: &str, entry_pos: Option<&str>| -> Option<Term> {
        let entry_pos_key = normalize_pos_tag(entry_pos);
        if let Some(candidates) = bases_by_key.get(lemma_key) {
            // Prefer a known compatible base before falling back to a legacy
            // unknown-POS row.
            if let Some(exact) = candidates.iter().copied().find(|base| {
                base.pos
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    && base_matches_form_pos(base, entry_pos)
            }) {
                return Some(exact.clone());
            }
            if let Some(unknown) = candidates.iter().copied().find(|base| {
                base.pos
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
            }) {
                return Some(unknown.clone());
            }
        }
        let parent_id = form_parents
            .get(&(lemma_key.to_string(), entry_pos_key))
            .or_else(|| {
                form_parents
                    .get(&(lemma_key.to_string(), String::new()))
            })?;
        let base = bases_by_id.get(parent_id)?;
        base_matches_form_pos(base, entry_pos).then(|| (*base).clone())
    };

    // One group per (surface, POS) so homograph forms can be created as
    // separate noun and verb rows that link to their own base.
    let mut groups: HashMap<(String, String), Vec<LemmaIndexEntry>> = HashMap::new();
    for entry in crate::repo::LemmaRepo::new(conn).all_entries()? {
        let pos_key = normalize_pos_tag(entry.pos.as_deref());
        groups
            .entry((entry.surface_key.clone(), pos_key))
            .or_default()
            .push(entry);
    }

    let mut summary = PopulateSummary::default();
    let mut group_keys: Vec<(String, String)> = groups.keys().cloned().collect();
    group_keys.sort();
    for group_key in group_keys {
        let Some(entries) = groups.remove(&group_key) else {
            continue;
        };
        let (surface, target_pos) = group_key;
        if existing_exact.contains(&(surface.clone(), target_pos.clone()))
            || existing_unknown.contains(&surface)
        {
            continue;
        }
        let candidates = lemma_candidates(&entries);
        let term_pos = (!target_pos.is_empty()).then_some(target_pos.as_str());
        let decision = decide_candidate(term_pos, &surface, &candidates);
        if decision.reason != LinkReason::Linked {
            tracing::debug!(
                "populate_forms {} ({:?}): {}",
                surface,
                term_pos,
                decision.reason.key()
            );
            summary.record_reason(decision.reason);
            continue;
        }
        let Some(candidate) = decision.candidate else {
            summary.conflicts += 1;
            continue;
        };
        let Some(base) = resolve_base(&candidate.lemma_key, candidate.pos.as_deref()) else {
            let has_known_incompatible_base = bases_by_key
                .get(candidate.lemma_key.as_str())
                .is_some_and(|bases| !bases.is_empty());
            summary.record_reason(if has_known_incompatible_base {
                LinkReason::PosMismatch
            } else {
                LinkReason::MissingBase
            });
            continue;
        };
        if !base_matches_form_pos(&base, candidate.pos.as_deref()) {
            summary.record_reason(LinkReason::PosMismatch);
            continue;
        }
        if !constrain_unknown_pos(conn, &base, candidate.pos.as_deref()) {
            summary.record_reason(LinkReason::PosUnknown);
            continue;
        }
        let pos_key = normalize_pos_tag(candidate.pos.as_deref());
        let display = display_form(&surface, candidate.pos.as_deref());
        // Insert the form and link it in one savepoint. A failed link must
        // roll back the freshly inserted row; otherwise it would remain as an
        // unintended new base word.
        conn.execute_batch("SAVEPOINT populate_form")?;
        let linked: ServiceResult<()> = (|| {
            // Store the POS as part of the new form row's identity so the noun
            // and verb senses stay distinct rows.
            repo.upsert_seed_pos(&display, &pos_key, "", "", None, base.status, &[])?;
            let Some(form) = repo.find_by_lc_pos_or_default(&surface, &pos_key)? else {
                return Err(ServiceError::Anyhow(anyhow::anyhow!(
                    "Neu angelegte Form {surface} wurde nicht gefunden"
                )));
            };
            families::link_parent(conn, form.id, base.id, ParentSource::Auto)
                .map_err(|error| ServiceError::Anyhow(anyhow::anyhow!("{error:?}")))?;
            Ok(())
        })();
        match linked {
            Ok(()) => {
                conn.execute_batch("RELEASE SAVEPOINT populate_form")?;
                summary.forms_added += 1;
            }
            Err(error) => {
                conn.execute_batch(
                    "ROLLBACK TO SAVEPOINT populate_form; RELEASE SAVEPOINT populate_form",
                )?;
                tracing::warn!("Form {surface} konnte nicht verknüpft werden: {error:?}");
                summary.conflicts += 1;
            }
        }
    }
    Ok(summary)
}

fn display_form(surface: &str, pos: Option<&str>) -> String {
    if matches!(pos, Some("NOUN" | "PROPN")) {
        let mut chars = surface.chars();
        if let Some(first) = chars.next() {
            let rest = chars.as_str();
            return format!("{}{rest}", first.to_uppercase());
        }
    }
    surface.to_string()
}
