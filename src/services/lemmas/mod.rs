//! Lemmatizer index: build with spaCy, apply to existing vocabulary, and
//! support lazy linking of terms added later.
//!
//! Orchestration only: the external provider lives in `provider`/`spacy`,
//! the wire protocol in `jsonl`. A scan is split into `prepare_scan`
//! (database reads), the provider call (no connection held), and
//! `apply_scan` (database writes) so the pooled connection is never held
//! while Python runs.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::services::{ServiceError, ServiceResult};

use crate::models::{ParentSource, Status, Term};
use crate::repo::lemmas::{LemmaIndexEntry, TextEntityEntry, TextLemmaEntry};
use crate::repo::{TermRepo, TextRepo, TextSummary};
use crate::services::families;
use crate::text::{
    decide_candidate, pos_matches_key_tag, stable_hash_hex, LinkReason, StableHasher,
};

pub mod jsonl;
pub mod provider;
pub mod spacy;

pub use provider::{Lemmatizer, LemmatizerError, LemmatizerOutput};
pub use spacy::SpaCyLemmatizer;

/// Bump when the index gains new fields or a better spaCy pass so every book
/// is rescanned once.
const INDEX_VERSION: &str = "pos-v3";

/// Compile-time hash of the embedded Python lemmatizer. Any script fix
/// invalidates stored scan fingerprints automatically.
static EMBEDDED_SCRIPT_HASH: LazyLock<String> =
    LazyLock::new(|| stable_hash_hex(spacy::EMBEDDED_SCRIPT.as_bytes()));

/// Result of an index run plus linking.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanSummary {
    pub texts: i64,
    pub texts_scanned: i64,
    pub texts_skipped: i64,
    pub pages: i64,
    pub tokens: i64,
    pub entries: i64,
    pub linked: i64,
    pub forms_added: i64,
    pub conflicts: i64,
    pub missing_base: i64,
    pub ambiguous: i64,
    pub pos_mismatch: i64,
    pub pos_unknown: i64,
    pub already_linked: i64,
    pub stats_refreshed: bool,
}

/// Result of applying an existing index.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplySummary {
    pub linked: i64,
    pub conflicts: i64,
    pub already_linked: i64,
    pub missing_base: i64,
    pub ambiguous: i64,
    pub pos_mismatch: i64,
    pub pos_unknown: i64,
    pub already_base: i64,
}

impl ApplySummary {
    fn record_reason(&mut self, reason: LinkReason) {
        match reason {
            LinkReason::Ambiguous => {
                self.ambiguous += 1;
                self.conflicts += 1;
            }
            LinkReason::PosMismatch => {
                self.pos_mismatch += 1;
                self.conflicts += 1;
            }
            LinkReason::PosUnknown => {
                self.pos_unknown += 1;
                self.conflicts += 1;
            }
            LinkReason::MissingBase => self.missing_base += 1,
            LinkReason::AlreadyBase | LinkReason::AlreadyLinked => self.already_base += 1,
            LinkReason::Linked => {}
        }
    }
}

/// Result of creating missing forms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PopulateSummary {
    pub forms_added: i64,
    pub conflicts: i64,
    pub missing_base: i64,
    pub ambiguous: i64,
    pub pos_mismatch: i64,
    pub pos_unknown: i64,
    pub already_base: i64,
}

impl PopulateSummary {
    fn record_reason(&mut self, reason: LinkReason) {
        match reason {
            LinkReason::Ambiguous => {
                self.ambiguous += 1;
                self.conflicts += 1;
            }
            LinkReason::PosMismatch => {
                self.pos_mismatch += 1;
                self.conflicts += 1;
            }
            LinkReason::PosUnknown => {
                self.pos_unknown += 1;
                self.conflicts += 1;
            }
            LinkReason::MissingBase => self.missing_base += 1,
            LinkReason::AlreadyBase | LinkReason::AlreadyLinked => self.already_base += 1,
            LinkReason::Linked => {}
        }
    }
}

/// Fingerprint of a text: model, index/protocol/script version, page and
/// word counts, and a stable hash of the ordered `(page_number, content)`
/// pairs. Editing a page with identical word count changes the hash and
/// triggers a rescan.
fn text_fingerprint(model: &str, text: &TextSummary, pages: &[(i64, String)]) -> String {
    let mut hasher = StableHasher::new();
    hasher.write_str(model);
    hasher.write_str(INDEX_VERSION);
    hasher.write_str(jsonl::PROTOCOL_VERSION);
    hasher.write_str(&EMBEDDED_SCRIPT_HASH);
    hasher.write_str(&text.page_count.to_string());
    hasher.write_str(&text.total_words.to_string());
    for (page_number, content) in pages {
        hasher.write_str(&page_number.to_string());
        hasher.write_str(content);
    }
    format!(
        "{model}|{INDEX_VERSION}|p{}|s{}|{}|{}|{}",
        jsonl::PROTOCOL_VERSION,
        EMBEDDED_SCRIPT_HASH.as_str(),
        text.page_count,
        text.total_words,
        hasher.finish_hex()
    )
}

/// Merges the per-text stored entries into the overall index. For the
/// same surface/lemma/part-of-speech triple, hits are summed; the display
/// form comes from the text with the most hits. Keeping the POS in the key
/// preserves homographs such as Essen (NOUN) and essen (VERB) as separate
/// index rows with independent counts.
fn aggregate_text_entries(entries: Vec<TextLemmaEntry>) -> Vec<LemmaIndexEntry> {
    struct Aggregate {
        entry: LemmaIndexEntry,
        best_hits: i64,
    }

    let mut map: HashMap<(String, String, String), Aggregate> = HashMap::new();
    for TextLemmaEntry { entry, .. } in entries {
        let key = (
            entry.surface_key.clone(),
            entry.lemma_key.clone(),
            entry.pos.clone().unwrap_or_default(),
        );
        let hits = entry.hits;
        match map.entry(key) {
            Entry::Vacant(vacant) => {
                vacant.insert(Aggregate {
                    entry,
                    best_hits: hits,
                });
            }
            Entry::Occupied(mut occupied) => {
                let aggregate = occupied.get_mut();
                if hits > aggregate.best_hits {
                    aggregate.best_hits = hits;
                    aggregate.entry.lemma_display = entry.lemma_display;
                }
                aggregate.entry.hits += hits;
            }
        }
    }

    let mut aggregated: Vec<LemmaIndexEntry> =
        map.into_values().map(|aggregate| aggregate.entry).collect();
    aggregated.sort_by(|left, right| {
        left.surface_key
            .cmp(&right.surface_key)
            .then_with(|| left.lemma_key.cmp(&right.lemma_key))
            .then_with(|| left.pos.cmp(&right.pos))
    });
    aggregated
}

/// One text whose fingerprint changed (or that was never scanned).
#[derive(Debug, Clone)]
pub struct PendingText {
    pub text_id: i64,
    pub fingerprint: String,
    pub pages: i64,
    pub tokens: i64,
}

/// Bookkeeping for a prepared scan, handed from `prepare_scan` to
/// `apply_scan` across the provider call.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScanMeta {
    pub texts: i64,
    pub texts_skipped: i64,
    pub pages: i64,
    pub tokens: i64,
}

/// Everything `apply_scan` needs besides the provider output.
#[derive(Debug, Default)]
pub struct PreparedScan {
    pub pending: Vec<PendingText>,
    pub records: Vec<(i64, String)>,
    pub meta: ScanMeta,
}

/// Builds the index incrementally: only new or changed texts run through
/// the provider. This step only reads from the database; it also deletes
/// orphaned index rows of removed texts.
pub fn prepare_scan(conn: &mut rusqlite::Connection, model: &str) -> ServiceResult<PreparedScan> {
    let texts = TextRepo::new(conn).list()?;
    if texts.is_empty() {
        return Err(ServiceError::Anyhow(anyhow::anyhow!(
            "Es gibt noch keine Texte zum Lemmatisieren."
        )));
    }

    crate::repo::LemmaRepo::new(conn).delete_orphans()?;
    let fingerprints = crate::repo::LemmaRepo::new(conn).text_fingerprints()?;
    let repo = TextRepo::new(conn);
    let mut pending: Vec<PendingText> = Vec::new();
    let mut records: Vec<(i64, String)> = Vec::new();
    let mut pages = 0i64;
    let mut tokens = 0i64;
    // Read pages one book at a time: unchanged books are hashed and dropped,
    // changed books move their pages directly into the provider records
    // without keeping a second in-memory copy of every book.
    for text in &texts {
        let page_rows = repo.page_entries(text.id)?;
        let fingerprint = text_fingerprint(model, text, &page_rows);
        match fingerprints.get(&text.id) {
            Some(stored) if stored == &fingerprint => {}
            _ => {
                pending.push(PendingText {
                    text_id: text.id,
                    fingerprint,
                    pages: text.page_count,
                    tokens: text.total_words,
                });
                pages += text.page_count;
                tokens += text.total_words;
                records.reserve(page_rows.len());
                for (_, content) in page_rows {
                    records.push((text.id, content));
                }
            }
        }
    }

    Ok(PreparedScan {
        meta: ScanMeta {
            texts: texts.len() as i64,
            texts_skipped: texts.len() as i64 - pending.len() as i64,
            pages,
            tokens,
        },
        pending,
        records,
    })
}

/// Stores the provider output, rebuilds the overall index, links forms
/// and existing vocabulary, then refreshes derived data. The overall index
/// is reassembled from all per-text stored entries. For book words whose
/// base form already exists, missing form rows are created and linked;
/// existing vocabulary is linked as well. Base forms are never created
/// automatically.
pub fn apply_scan(
    conn: &mut rusqlite::Connection,
    prepared: PreparedScan,
    output: LemmatizerOutput,
    model: &str,
) -> ServiceResult<ScanSummary> {
    let PreparedScan { pending, meta, .. } = prepared;
    let already_linked = TermRepo::new(conn).count_linked()?;

    // Group the provider output once instead of filtering the whole output
    // for every pending text (quadratic when many books changed at once).
    let mut entries_by_text: HashMap<i64, Vec<LemmaIndexEntry>> = HashMap::new();
    for entry in output.entries {
        entries_by_text
            .entry(entry.text_id)
            .or_default()
            .push(entry.entry);
    }
    let mut entities_by_text: HashMap<i64, Vec<TextEntityEntry>> = HashMap::new();
    for entity in output.entities {
        entities_by_text
            .entry(entity.text_id)
            .or_default()
            .push(entity);
    }

    let tx = conn.transaction()?;
    let lemma_repo = crate::repo::LemmaRepo::new(&tx);
    let mut affected_surfaces: HashSet<String> = HashSet::new();
    for pending_text in &pending {
        let text_entries = entries_by_text
            .remove(&pending_text.text_id)
            .unwrap_or_default();
        let text_entities = entities_by_text
            .remove(&pending_text.text_id)
            .unwrap_or_default();
        affected_surfaces.extend(lemma_repo.surfaces_for_text(pending_text.text_id)?);
        affected_surfaces.extend(
            text_entries
                .iter()
                .map(|entry| entry.surface_key.clone()),
        );
        lemma_repo.replace_for_text(pending_text.text_id, &text_entries)?;
        lemma_repo.replace_entities_for_text(pending_text.text_id, &text_entities)?;
        lemma_repo.record_text_scan(pending_text.text_id, &pending_text.fingerprint, model)?;
    }
    // Rebuild only the overall-index rows for surfaces whose per-text rows
    // changed. A scan with no pending texts keeps the whole index untouched.
    if !pending.is_empty() {
        let mut surfaces: Vec<String> = affected_surfaces.into_iter().collect();
        surfaces.sort();
        let aggregate =
            aggregate_text_entries(lemma_repo.text_entries_for_surfaces(&surfaces)?);
        lemma_repo.delete_index_surfaces(&surfaces)?;
        lemma_repo.insert_entries(&aggregate)?;
    }
    let entries = lemma_repo.count()? as usize;
    let bases_before: i64 = tx.query_row(
        "SELECT COUNT(*) FROM terms WHERE parent_id IS NULL",
        [],
        |row| row.get(0),
    )?;
    let populated = populate_forms(&tx)?;
    let applied = apply_index(&tx)?;
    // Defense in depth: a scan may add linked forms, but never new base
    // words. Roll back the whole scan if any code path violates that.
    let bases_after: i64 = tx.query_row(
        "SELECT COUNT(*) FROM terms WHERE parent_id IS NULL",
        [],
        |row| row.get(0),
    )?;
    if bases_after > bases_before {
        return Err(ServiceError::Anyhow(anyhow::anyhow!(
            "Lemma-Scan hat {} neue Grundform(en) angelegt; ?nderungen wurden zur?ckgerollt.",
            bases_after - bases_before
        )));
    }
    tx.commit()?;
    crate::services::sync_term_positions(conn)?;
    crate::services::families::normalize_families(conn)?;

    let links_changed = applied.linked > 0 || populated.forms_added > 0;
    let pending_ids: Vec<i64> = pending.iter().map(|entry| entry.text_id).collect();
    let stats_refreshed = !pending_ids.is_empty() || links_changed;
    if links_changed {
        // New form links can change the status/texts of a family, which may
        // affect counts in every text; defer the refresh to the Library.
        crate::services::library_stats::mark_all_texts_dirty(conn, true, true)?;
    }
    if !pending_ids.is_empty() {
        // Changed books got a new lemma/entity index, affecting likely-name
        // exclusions and difficulty.
        crate::services::library_stats::mark_texts_dirty(conn, &pending_ids, true, true)?;
    }

    Ok(ScanSummary {
        texts: meta.texts,
        texts_scanned: pending.len() as i64,
        texts_skipped: meta.texts_skipped,
        pages: meta.pages,
        tokens: meta.tokens,
        entries: entries as i64,
        linked: applied.linked,
        forms_added: populated.forms_added,
        conflicts: applied.conflicts + populated.conflicts,
        missing_base: applied.missing_base + populated.missing_base,
        ambiguous: applied.ambiguous + populated.ambiguous,
        pos_mismatch: applied.pos_mismatch + populated.pos_mismatch,
        pos_unknown: applied.pos_unknown + populated.pos_unknown,
        already_linked,
        stats_refreshed,
    })
}

/// Converts lemma-index rows into the plain domain candidates used for
/// POS-aware candidate selection.
fn lemma_candidates(entries: &[LemmaIndexEntry]) -> Vec<crate::text::LemmaCandidate> {
    entries
        .iter()
        .map(|entry| crate::text::LemmaCandidate {
            surface_key: entry.surface_key.clone(),
            lemma_key: entry.lemma_key.clone(),
            lemma_display: entry.lemma_display.clone(),
            pos: entry.pos.clone(),
            hits: entry.hits,
        })
        .collect()
}

/// Maps a spaCy tag or canonical POS key to the vocabulary POS key used in
/// `terms.pos`.
fn normalize_pos_tag(pos: Option<&str>) -> String {
    pos.and_then(crate::models::Pos::from_tag)
        .map(|pos| pos.key().to_string())
        .unwrap_or_default()
}

/// Locks an unknown-POS row to the candidate's POS when no conflicting row
/// already occupies that `(key, pos)` identity. Returns `false` when the
/// row cannot be made compatible (for example because another row already
/// owns the identity), so callers do not create a link that a later POS sync
/// would contradict.
pub(crate) fn constrain_unknown_pos(
    conn: &rusqlite::Connection,
    term: &Term,
    lemma_pos: Option<&str>,
) -> bool {
    let tag = lemma_pos.map(str::trim).filter(|value| !value.is_empty());
    if let Some(current) = term
        .pos
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return tag.is_some_and(|tag| pos_matches_key_tag(current, tag));
    }
    let Some(tag) = tag else {
        return false;
    };
    let pos_key = normalize_pos_tag(Some(tag));
    if pos_key.is_empty() {
        return false;
    }
    let repo = TermRepo::new(conn);
    match repo.find_by_lc_pos(&term.text_lc, &pos_key) {
        Ok(Some(existing)) if existing.id != term.id => return false,
        Ok(_) => {}
        Err(_) => return false,
    }
    if let Err(error) = repo.set_pos(term.id, &pos_key) {
        tracing::warn!("POS für {} konnte nicht gesetzt werden: {error}", term.text);
        return false;
    }
    true
}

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

/// Applies the existing index to base words without a link.
pub fn apply_index(conn: &rusqlite::Connection) -> ServiceResult<ApplySummary> {
    type Group = (String, Status, Option<String>, Vec<LemmaIndexEntry>);
    let mut groups: HashMap<i64, Group> = HashMap::new();
    for row in crate::repo::LemmaRepo::new(conn).apply_candidates()? {
        groups
            .entry(row.term_id)
            .and_modify(|group| group.3.push(row.entry.clone()))
            .or_insert((row.key, row.status, row.term_pos, vec![row.entry]));
    }

    let already_linked = TermRepo::new(conn).count_linked()?;

    let repo = TermRepo::new(conn);
    let mut summary = ApplySummary {
        already_linked,
        ..ApplySummary::default()
    };
    let mut term_ids: Vec<i64> = groups.keys().copied().collect();
    term_ids.sort_unstable();
    for term_id in term_ids {
        let Some((key, _status, term_pos, entries)) = groups.remove(&term_id) else {
            continue;
        };
        let candidates = lemma_candidates(&entries);
        let decision = decide_candidate(term_pos.as_deref(), &key, &candidates);
        if decision.reason != LinkReason::Linked {
            tracing::debug!(
                "apply_index {} ({:?}): {}",
                key,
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
        let lemma_key = candidate.lemma_key.clone();
        if lemma_key == key {
            summary.record_reason(LinkReason::AlreadyBase);
            continue;
        }
        // Link only to a base with a compatible POS: the verb sense of
        // "essen" links to essen (verb), never to Essen (noun).
        let parent = match repo.find_base_for_auto(&lemma_key, candidate.pos.as_deref())? {
            Some(parent) if parent.parent_id.is_some() => {
                summary.record_reason(LinkReason::PosMismatch);
                continue;
            }
            Some(parent) => parent,
            None => {
                // Only existing base forms are linked. Missing base forms
                // stay in the index until the user creates them; an existing
                // base with a different known POS is a POS conflict.
                let has_incompatible_base = repo
                    .find_all_by_lc(&lemma_key)?
                    .into_iter()
                    .any(|term| term.parent_id.is_none());
                summary.record_reason(if has_incompatible_base {
                    LinkReason::PosMismatch
                } else {
                    LinkReason::MissingBase
                });
                continue;
            }
        };
        if parent.id == term_id {
            summary.record_reason(LinkReason::AlreadyBase);
            continue;
        }
        let Some(term) = repo.find_by_ids(&[term_id])?.into_iter().next() else {
            summary.record_reason(LinkReason::MissingBase);
            continue;
        };
        if !constrain_unknown_pos(conn, &term, candidate.pos.as_deref())
            || !constrain_unknown_pos(conn, &parent, candidate.pos.as_deref())
        {
            summary.record_reason(LinkReason::PosUnknown);
            continue;
        }
        match families::link_parent(conn, term_id, parent.id, ParentSource::Auto) {
            Ok(()) => summary.linked += 1,
            Err(error) => {
                tracing::warn!("Lemma-Verknüpfung für {key} übersprungen: {error:?}");
                summary.conflicts += 1;
            }
        }
    }
    Ok(summary)
}

/// Index status for the Lemmatize page.
pub fn index_status(conn: &rusqlite::Connection) -> ServiceResult<(i64, Option<String>)> {
    Ok((
        crate::repo::LemmaRepo::new(conn).count()?,
        crate::repo::LemmaRepo::new(conn).last_built()?,
    ))
}

/// Sample mappings for the Lemmatize page.
pub fn index_sample(
    conn: &rusqlite::Connection,
    limit: i64,
) -> ServiceResult<Vec<LemmaIndexEntry>> {
    Ok(crate::repo::LemmaRepo::new(conn).sample(limit)?)
}

#[cfg(test)]
mod tests {
    use super::jsonl::{
        parse_index_jsonl, parse_text_entities_jsonl, parse_text_index_jsonl, parse_text_output_jsonl,
    };
    use super::*;
    use crate::repo::lemmas;
    use crate::repo::{TermRepo, TextRepo};

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    fn seed(conn: &rusqlite::Connection, text: &str, status: Status) -> i64 {
        let repo = TermRepo::new(conn);
        repo.upsert_seed(text, "", "", None, status, &[]).unwrap();
        repo.find_by_lc(text).unwrap().unwrap().id
    }

    #[test]
    fn parses_and_normalizes_jsonl_and_merges_duplicates() {
        let jsonl = r#"{"protocol_version":"2","surface":"Häuser","lemma":"Haus","lemma_key":"haus","pos":"NOUN","hits":12}
{"protocol_version":"2","surface":"häuser","lemma":"Haus","lemma_key":"haus","pos":"NOUN","hits":3}"#;
        let entries = parse_index_jsonl(jsonl).unwrap();
        // Both raw forms normalize to the same NFC key; hits are merged
        // defensively instead of producing a UNIQUE conflict on insert.
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].surface_key, "häuser");
        assert_eq!(entries[0].lemma_key, "haus");
        assert_eq!(entries[0].lemma_display, "Haus");
        assert_eq!(entries[0].hits, 15);

        let wrong_protocol = r#"{"protocol_version":"1","surface":"Haus","lemma":"Haus","lemma_key":"haus","hits":1}"#;
        assert!(parse_index_jsonl(wrong_protocol).is_err());
        let missing_protocol = r#"{"surface":"Haus","lemma":"Haus","lemma_key":"haus","hits":1}"#;
        assert!(parse_index_jsonl(missing_protocol).is_err());
    }

    #[test]
    fn parses_text_entries_with_text_id_and_canonical_display() {
        let jsonl = r#"{"protocol_version":"2","text_id":7,"surface":"Häuser","lemma":"Haus","lemma_key":"haus","pos":"NOUN","hits":12}"#;
        let entries = parse_text_index_jsonl(jsonl).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text_id, 7);
        assert_eq!(entries[0].entry.surface_key, "häuser");
        assert_eq!(entries[0].entry.lemma_display, "Haus");
        assert_eq!(entries[0].entry.hits, 12);

        let verb = r#"{"protocol_version":"2","text_id":7,"surface":"ging","lemma":"Ging","lemma_key":"gehen","pos":"VERB","hits":4}"#;
        let entries = parse_text_index_jsonl(verb).unwrap();
        assert_eq!(entries[0].entry.lemma_display, "gehen");

        let missing = r#"{"protocol_version":"2","surface":"Häuser","lemma":"Haus","lemma_key":"haus","hits":1}"#;
        assert!(parse_text_index_jsonl(missing).is_err());
    }

    #[test]
    fn parses_entity_entries_with_text_id() {
        let jsonl = r#"{"protocol_version":"2","text_id":7,"surface":"Viola","lemma":"Viola","lemma_key":"viola","pos":"PROPN","ent_type":"PER","hits":2,"ent_hits":2}
{"protocol_version":"2","text_id":7,"surface":"Haus","lemma":"Haus","lemma_key":"haus","pos":"NOUN","ent_type":null,"hits":3}"#;
        let entries = parse_text_entities_jsonl(jsonl).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].text_id, 7);
        assert_eq!(entries[0].surface_key, "viola");
        assert_eq!(entries[0].ent_type, "PER");
        assert_eq!(entries[0].hits, 2);
    }

    #[test]
    fn combined_jsonl_parser_returns_entries_and_entities_in_one_pass() {
        let jsonl = r#"{"protocol_version":"2","text_id":7,"surface":"Viola","lemma":"Viola","lemma_key":"viola","pos":"PROPN","ent_type":"PER","hits":2,"ent_hits":2}
{"protocol_version":"2","text_id":7,"surface":"Haus","lemma":"Haus","lemma_key":"haus","pos":"NOUN","ent_type":null,"hits":3}"#;
        let (entries, entities) = parse_text_output_jsonl(jsonl).unwrap();
        assert_eq!(entries.len(), 2);
        let viola_entry = entries
            .iter()
            .find(|entry| entry.entry.surface_key == "viola")
            .unwrap();
        assert_eq!(viola_entry.entry.lemma_key, "viola");
        let haus_entry = entries
            .iter()
            .find(|entry| entry.entry.surface_key == "haus")
            .unwrap();
        assert_eq!(haus_entry.entry.hits, 3);
        assert_eq!(entities.len(), 1);
        assert_eq!(entities[0].surface_key, "viola");
        assert_eq!(entities[0].ent_type, "PER");
        assert_eq!(entities[0].hits, 2);
    }

    #[test]
    fn aggregates_per_text_entries_and_keeps_pos_as_part_of_the_key() {
        let entry = |surface: &str, lemma: &str, pos: &str, hits: i64| TextLemmaEntry {
            text_id: 1,
            entry: LemmaIndexEntry {
                surface_key: surface.into(),
                lemma_key: lemma.into(),
                lemma_display: lemma.into(),
                pos: Some(pos.into()),
                hits,
            },
        };
        let aggregated = aggregate_text_entries(vec![
            entry("häuser", "haus", "NOUN", 3),
            TextLemmaEntry {
                text_id: 2,
                entry: LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("PROPN".into()),
                    hits: 5,
                },
            },
            entry("ging", "gehen", "VERB", 2),
        ]);
        // Homographs with different POS stay separate instead of collapsing
        // into one row: the same surface can be NOUN and PROPN.
        assert_eq!(aggregated.len(), 3);
        let noun = aggregated
            .iter()
            .find(|entry| entry.surface_key == "häuser" && entry.pos.as_deref() == Some("NOUN"))
            .unwrap();
        assert_eq!(noun.hits, 3);
        let propn = aggregated
            .iter()
            .find(|entry| entry.surface_key == "häuser" && entry.pos.as_deref() == Some("PROPN"))
            .unwrap();
        assert_eq!(propn.hits, 5);
        assert_eq!(propn.lemma_display, "Haus");
    }

    #[test]
    fn per_text_index_roundtrips_and_tracks_fingerprints() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let text_id = TextRepo::new(&conn)
            .create_with_pages("Buch", "paste", &[("Hallo Welt".into(), 2)])
            .unwrap();
        let entries = vec![LemmaIndexEntry {
            surface_key: "welt".into(),
            lemma_key: "welt".into(),
            lemma_display: "Welt".into(),
            pos: Some("NOUN".into()),
            hits: 2,
        }];
        crate::repo::LemmaRepo::new(&conn)
            .replace_for_text(text_id, &entries)
            .unwrap();
        crate::repo::LemmaRepo::new(&conn)
            .record_text_scan(text_id, "modell|1|2", "modell")
            .unwrap();

        let stored = crate::repo::LemmaRepo::new(&conn)
            .all_text_entries()
            .unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].text_id, text_id);
        assert_eq!(
            crate::repo::LemmaRepo::new(&conn)
                .text_fingerprints()
                .unwrap()
                .get(&text_id)
                .map(String::as_str),
            Some("modell|1|2")
        );

        crate::repo::LemmaRepo::new(&conn)
            .replace_for_text(text_id, &[])
            .unwrap();
        assert!(crate::repo::LemmaRepo::new(&conn)
            .all_text_entries()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn orphaned_text_index_rows_are_removed() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let text_id = TextRepo::new(&conn)
            .create_with_pages("Weg", "paste", &[("Hallo".into(), 1)])
            .unwrap();
        let entries = vec![LemmaIndexEntry {
            surface_key: "hallo".into(),
            lemma_key: "hallo".into(),
            lemma_display: "hallo".into(),
            pos: None,
            hits: 1,
        }];
        crate::repo::LemmaRepo::new(&conn)
            .replace_for_text(text_id, &entries)
            .unwrap();
        crate::repo::LemmaRepo::new(&conn)
            .record_text_scan(text_id, "modell|1|1", "modell")
            .unwrap();

        // An edit without active foreign keys leaves orphaned rows
        // behind; the next scan cleans them up.
        conn.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        conn.execute("DELETE FROM texts WHERE id = ?1", [text_id])
            .unwrap();
        assert!(!crate::repo::LemmaRepo::new(&conn)
            .all_text_entries()
            .unwrap()
            .is_empty());

        crate::repo::LemmaRepo::new(&conn).delete_orphans().unwrap();
        assert!(crate::repo::LemmaRepo::new(&conn)
            .all_text_entries()
            .unwrap()
            .is_empty());
        assert!(!crate::repo::LemmaRepo::new(&conn)
            .text_fingerprints()
            .unwrap()
            .contains_key(&text_id));
    }

    #[test]
    fn populate_adds_forms_for_existing_bases_only() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let base = seed(&conn, "Haus", Status::Known);
        lemmas::replace_all(
            &conn,
            &[
                LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 5,
                },
                LemmaIndexEntry {
                    surface_key: "hause".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 2,
                },
                LemmaIndexEntry {
                    surface_key: "fehlt".into(),
                    lemma_key: "fehlen".into(),
                    lemma_display: "fehlen".into(),
                    pos: Some("VERB".into()),
                    hits: 1,
                },
            ],
        )
        .unwrap();
        let summary = populate_forms(&conn).unwrap();
        assert_eq!(summary.forms_added, 2);
        assert_eq!(summary.conflicts, 0);
        assert_eq!(summary.missing_base, 1);
        let repo = TermRepo::new(&conn);
        for word in ["Häuser", "Hause"] {
            let term = repo.find_by_lc(word).unwrap().unwrap();
            assert_eq!(term.parent_id, Some(base));
            assert_eq!(term.status, Status::Known);
        }
        assert!(repo.find_by_lc("fehlen").unwrap().is_none());
    }

    #[test]
    fn failed_form_link_rolls_back_the_form_instead_of_creating_a_base_word() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        seed(&conn, "Haus", Status::Known);
        lemmas::replace_all(
            &conn,
            &[LemmaIndexEntry {
                surface_key: "häuser".into(),
                lemma_key: "haus".into(),
                lemma_display: "Haus".into(),
                pos: Some("NOUN".into()),
                hits: 5,
            }],
        )
        .unwrap();
        let base_count = |conn: &rusqlite::Connection| -> i64 {
            conn.query_row(
                "SELECT COUNT(*) FROM terms WHERE parent_id IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap()
        };
        let before = base_count(&conn);
        conn.execute_batch(
            "CREATE TRIGGER fail_auto_link BEFORE UPDATE OF parent_id ON terms
             WHEN NEW.parent_id IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 'link blocked'); END;",
        )
        .unwrap();
        let summary = populate_forms(&conn).unwrap();
        assert_eq!(summary.forms_added, 0);
        assert_eq!(summary.conflicts, 1);
        assert_eq!(base_count(&conn), before, "scan must not add base words");
        assert!(TermRepo::new(&conn)
            .find_by_lc("häuser")
            .unwrap()
            .is_none());

        conn.execute_batch("DROP TRIGGER fail_auto_link;").unwrap();
        let summary = populate_forms(&conn).unwrap();
        assert_eq!(summary.forms_added, 1);
        assert_eq!(base_count(&conn), before);
    }

    #[test]
    fn scan_without_pending_texts_keeps_the_index_and_links_new_bases() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let imported =
            crate::services::import_text(&mut conn, "T", "Häuser", 150).unwrap();
        let model = "test-model";
        let prepared = prepare_scan(&mut conn, model).unwrap();
        let output = LemmatizerOutput {
            entries: vec![TextLemmaEntry {
                text_id: imported.text_id,
                entry: LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 1,
                },
            }],
            entities: Vec::new(),
        };
        let first = apply_scan(&mut conn, prepared, output, model).unwrap();
        assert_eq!(first.entries, 1);
        assert_eq!(first.missing_base, 1);

        // Nothing changed text-wise, but the user added the base word. The
        // scan skips spaCy and rebuilding the global index, yet links forms.
        let prepared = prepare_scan(&mut conn, model).unwrap();
        assert!(prepared.pending.is_empty());
        let _haus = seed(&conn, "Haus", Status::Known);
        let summary = apply_scan(&mut conn, prepared, LemmatizerOutput::default(), model).unwrap();
        assert_eq!(summary.texts_scanned, 0);
        assert_eq!(summary.entries, 1);
        assert_eq!(summary.forms_added, 1);
        let form = TermRepo::new(&conn).find_by_lc("häuser").unwrap().unwrap();
        assert!(form.parent_id.is_some());
    }

    #[test]
    fn populate_skips_existing_terms() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let base = seed(&conn, "Haus", Status::Known);
        let form = seed(&conn, "Häuser", Status::Unknown);
        lemmas::replace_all(
            &conn,
            &[LemmaIndexEntry {
                surface_key: "häuser".into(),
                lemma_key: "haus".into(),
                lemma_display: "Haus".into(),
                pos: Some("NOUN".into()),
                hits: 5,
            }],
        )
        .unwrap();
        let summary = populate_forms(&conn).unwrap();
        assert_eq!(summary.forms_added, 0);
        let repo = TermRepo::new(&conn);
        let term = repo.find_by_lc("häuser").unwrap().unwrap();
        assert_eq!(term.id, form);
        assert_eq!(term.parent_id, None);
        assert!(repo.find_by_lc("haus").unwrap().is_some());
        assert_eq!(repo.find_by_lc("haus").unwrap().unwrap().id, base);
    }

    #[test]
    fn populate_uses_strict_decision_and_follows_known_forms_to_their_base() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let _dehnen = seed(&conn, "dehnen", Status::Unknown);
        let erobern = seed(&conn, "erobern", Status::Unknown);
        let erobert = seed(&conn, "erobert", Status::Unknown);
        let _grinsen = seed(&conn, "grinsen", Status::Unknown);
        families::link_parent(&conn, erobert, erobern, ParentSource::Auto).unwrap();
        lemmas::replace_all(
            &conn,
            &[
                LemmaIndexEntry {
                    surface_key: "dehnten".into(),
                    lemma_key: "dehnten".into(),
                    lemma_display: "dehnten".into(),
                    pos: Some("VERB".into()),
                    hits: 2,
                },
                LemmaIndexEntry {
                    surface_key: "dehnten".into(),
                    lemma_key: "dehnen".into(),
                    lemma_display: "dehnen".into(),
                    pos: Some("VERB".into()),
                    hits: 1,
                },
                LemmaIndexEntry {
                    surface_key: "eroberten".into(),
                    lemma_key: "erobert".into(),
                    lemma_display: "erobert".into(),
                    pos: Some("ADJ".into()),
                    hits: 7,
                },
                LemmaIndexEntry {
                    surface_key: "eroberten".into(),
                    lemma_key: "erobern".into(),
                    lemma_display: "erobern".into(),
                    pos: Some("VERB".into()),
                    hits: 4,
                },
                LemmaIndexEntry {
                    surface_key: "grinste".into(),
                    lemma_key: "grinsen".into(),
                    lemma_display: "grinsen".into(),
                    pos: Some("VERB".into()),
                    hits: 82,
                },
                LemmaIndexEntry {
                    surface_key: "grinste".into(),
                    lemma_key: "grinsten".into(),
                    lemma_display: "grinsten".into(),
                    pos: Some("VERB".into()),
                    hits: 72,
                },
            ],
        )
        .unwrap();
        let summary = populate_forms(&conn).unwrap();
        // "eroberten" has an ADJ and a VERB reading; both become separate
        // form senses. "dehnten" wins its own identity candidate (AlreadyBase),
        // and "grinste" is too close to its competing lemma (82 vs 72).
        assert_eq!(summary.forms_added, 2);
        assert_eq!(summary.conflicts, 1);
        assert_eq!(summary.ambiguous, 1);
        assert_eq!(summary.already_base, 1);
        let repo = TermRepo::new(&conn);
        let (surface, base_id) = ("eroberten", erobern);
        let forms = repo.find_all_by_lc(surface).unwrap();
        assert!(!forms.is_empty());
        assert!(forms.iter().all(|form| form.parent_id == Some(base_id)), "{surface}");
        assert_eq!(repo.find_all_by_lc("eroberten").unwrap().len(), 2);
        assert!(repo.find_all_by_lc("grinste").unwrap().is_empty());
        assert!(repo.find_all_by_lc("dehnten").unwrap().is_empty());
    }

    #[test]
    fn populate_forms_requires_pos_compatibility_and_links_homograph_senses_separately() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        // A base whose stored POS is noun must not receive a VERB entry's form.
        let _haus = seed(&conn, "Haus", Status::Unknown);
        conn.execute("UPDATE terms SET pos = 'noun' WHERE text_lc = 'haus'", [])
            .unwrap();
        lemmas::replace_all(
            &conn,
            &[LemmaIndexEntry {
                surface_key: "hauses".into(),
                lemma_key: "haus".into(),
                lemma_display: "Haus".into(),
                pos: Some("VERB".into()),
                hits: 50,
            }],
        )
        .unwrap();
        let summary = populate_forms(&conn).unwrap();
        assert_eq!(summary.forms_added, 0);
        assert_eq!(summary.conflicts, 1);
        assert!(TermRepo::new(&conn).find_by_lc("hauses").unwrap().is_none());

        // A noun base and a verb base with the same surface form must each
        // receive their own sense: bande (NOUN) -> Band, bande (VERB) -> binden.
        let band = seed(&conn, "Band", Status::Unknown);
        let binden = seed(&conn, "binden", Status::Unknown);
        conn.execute("UPDATE terms SET pos = 'noun' WHERE text_lc = 'band'", [])
            .unwrap();
        conn.execute("UPDATE terms SET pos = 'verb' WHERE text_lc = 'binden'", [])
            .unwrap();
        lemmas::replace_all(
            &conn,
            &[
                LemmaIndexEntry {
                    surface_key: "bande".into(),
                    lemma_key: "band".into(),
                    lemma_display: "Band".into(),
                    pos: Some("NOUN".into()),
                    hits: 10,
                },
                LemmaIndexEntry {
                    surface_key: "bande".into(),
                    lemma_key: "binden".into(),
                    lemma_display: "binden".into(),
                    pos: Some("VERB".into()),
                    hits: 8,
                },
            ],
        )
        .unwrap();
        let summary = populate_forms(&conn).unwrap();
        assert_eq!(summary.forms_added, 2);
        assert_eq!(summary.conflicts, 0);
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc_pos("bande", "noun")
                .unwrap()
                .unwrap()
                .parent_id,
            Some(band)
        );
        assert_eq!(
            repo.find_by_lc_pos("bande", "verb")
                .unwrap()
                .unwrap()
                .parent_id,
            Some(binden)
        );
    }

    #[test]
    fn apply_links_and_creates_bases_without_touching_manual_links() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let text =
            crate::services::import_text(&mut conn, "T", "Häuser gingen. Häuser gingen.", 150)
                .unwrap();
        assert!(TextRepo::new(&conn)
            .word_stats(text.text_id)
            .unwrap()
            .is_none());
        let haus = seed(&conn, "Haus", Status::Known);
        let _haeuser = seed(&conn, "Häuser", Status::Unknown);
        let gehen = seed(&conn, "gehen", Status::Unknown);
        let _ging = seed(&conn, "ging", Status::Learning);
        let _manual = seed(&conn, "manuell", Status::Unknown);

        lemmas::replace_all(
            &conn,
            &[
                LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 1,
                },
                LemmaIndexEntry {
                    surface_key: "ging".into(),
                    lemma_key: "gehen".into(),
                    lemma_display: "gehen".into(),
                    pos: Some("VERB".into()),
                    hits: 1,
                },
                LemmaIndexEntry {
                    surface_key: "manuell".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: None,
                    hits: 1,
                },
            ],
        )
        .unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1 WHERE text_lc = 'manuell'",
            [haus],
        )
        .unwrap();

        let summary = apply_index(&conn).unwrap();
        assert_eq!(summary.linked, 2);
        let repo = TermRepo::new(&conn);
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().parent_id,
            Some(haus)
        );
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().status,
            Status::Known
        );
        assert_eq!(
            repo.find_by_lc("ging").unwrap().unwrap().parent_id,
            Some(gehen)
        );
        assert_eq!(
            repo.find_by_lc("ging").unwrap().unwrap().status,
            Status::Learning
        );
        assert_eq!(
            repo.find_by_lc("manuell").unwrap().unwrap().parent_id,
            Some(haus)
        );
    }

    #[test]
    fn apply_skips_matching_surface_with_wrong_pos() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "fragen",
            "to ask",
            "",
            None,
            Status::Unknown,
            &[("pos".to_string(), "verb".to_string())],
        )
        .unwrap();
        repo.upsert_seed(
            "Frage",
            "question",
            "",
            None,
            Status::Unknown,
            &[("pos".to_string(), "noun".to_string())],
        )
        .unwrap();
        lemmas::replace_all(
            &conn,
            &[LemmaIndexEntry {
                surface_key: "fragen".into(),
                lemma_key: "frage".into(),
                lemma_display: "Frage".into(),
                pos: Some("NOUN".into()),
                hits: 10,
            }],
        )
        .unwrap();
        let summary = apply_index(&conn).unwrap();
        assert_eq!(summary.linked, 0);
        assert_eq!(summary.conflicts, 1);
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("fragen")
                .unwrap()
                .unwrap()
                .parent_id,
            None
        );
    }

    #[test]
    fn unknown_index_pos_is_never_a_wildcard() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let _haus = seed(&conn, "Haus", Status::Known);
        let _haeuser = seed(&conn, "Häuser", Status::Known);
        lemmas::replace_all(
            &conn,
            &[LemmaIndexEntry {
                surface_key: "häuser".into(),
                lemma_key: "haus".into(),
                lemma_display: "Haus".into(),
                pos: None,
                hits: 10,
            }],
        )
        .unwrap();
        let summary = apply_index(&conn).unwrap();
        assert_eq!(summary.linked, 0);
        assert_eq!(summary.pos_unknown, 1);
        assert_eq!(summary.conflicts, 1);
        assert_eq!(
            TermRepo::new(&conn)
                .find_by_lc("häuser")
                .unwrap()
                .unwrap()
                .parent_id,
            None
        );
    }

    #[test]
    fn provisional_pos_is_persisted_and_survives_sync_and_rescan() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let haus = seed(&conn, "Haus", Status::Unknown);
        let haeuser = seed(&conn, "Häuser", Status::Unknown);
        lemmas::replace_all(
            &conn,
            &[
                LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 5,
                },
                LemmaIndexEntry {
                    surface_key: "haus".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("VERB".into()),
                    hits: 100,
                },
            ],
        )
        .unwrap();
        let summary = apply_index(&conn).unwrap();
        assert_eq!(summary.linked, 1);
        let repo = TermRepo::new(&conn);
        let load = |id: i64| repo.find_by_ids(&[id]).unwrap().into_iter().next().unwrap();
        assert_eq!(load(haus).pos.as_deref(), Some("noun"));
        assert_eq!(load(haeuser).pos.as_deref(), Some("noun"));
        assert_eq!(load(haeuser).parent_id, Some(haus));

        // POS sync is write-once and must keep the constrained row intact.
        crate::services::sync_term_positions(&mut conn).unwrap();
        let repo = TermRepo::new(&conn);
        let load = |id: i64| repo.find_by_ids(&[id]).unwrap().into_iter().next().unwrap();
        assert_eq!(load(haus).pos.as_deref(), Some("noun"));
        assert_eq!(load(haeuser).pos.as_deref(), Some("noun"));
        // Rescanning the same index is idempotent.
        let again = apply_index(&conn).unwrap();
        assert_eq!(again.linked, 0);
        assert_eq!(again.conflicts, 0);
    }

    #[test]
    fn incremental_rescan_replaces_only_changed_text_contributions() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let text_repo = TextRepo::new(&conn);
        let first = text_repo
            .create_with_pages("A", "paste", &[("Häuser gehen".into(), 2)])
            .unwrap();
        let second = text_repo
            .create_with_pages("B", "paste", &[("Häuser".into(), 1)])
            .unwrap();
        let model = "test-model";
        let run = |conn: &mut rusqlite::Connection, first_entries: Vec<LemmaIndexEntry>| {
            let prepared = prepare_scan(conn, model).unwrap();
            let output = LemmatizerOutput {
                entries: first_entries
                    .into_iter()
                    .map(|entry| TextLemmaEntry {
                        text_id: first,
                        entry,
                    })
                    .chain(std::iter::once(TextLemmaEntry {
                        text_id: second,
                        entry: LemmaIndexEntry {
                            surface_key: "häuser".into(),
                            lemma_key: "haus".into(),
                            lemma_display: "Häuser".into(),
                            pos: Some("NOUN".into()),
                            hits: 3,
                        },
                    }))
                    .collect(),
                entities: Vec::new(),
            };
            apply_scan(conn, prepared, output, model).unwrap()
        };
        let entry = |surface: &str, lemma: &str, display: &str, hits: i64| LemmaIndexEntry {
            surface_key: surface.into(),
            lemma_key: lemma.into(),
            lemma_display: display.into(),
            pos: Some("NOUN".into()),
            hits,
        };
        run(
            &mut conn,
            vec![
                entry("häuser", "haus", "Haus", 5),
                entry("ging", "gehen", "gehen", 1),
            ],
        );
        let load = |conn: &rusqlite::Connection| -> Vec<(String, String, i64)> {
            let mut stmt = conn
                .prepare(
                    "SELECT surface_key, lemma_display, hits FROM lemma_index
                      ORDER BY surface_key, lemma_key, pos",
                )
                .unwrap();
            let mut rows: Vec<(String, String, i64)> = stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .unwrap()
                .map(std::result::Result::unwrap)
                .collect();
            rows.sort();
            rows
        };
        assert_eq!(
            load(&conn),
            vec![
                ("ging".into(), "gehen".into(), 1),
                ("häuser".into(), "Haus".into(), 8),
            ]
        );

        // Change only the first book: its old "ging" row must disappear and
        // the shared surface must be re-aggregated from both books.
        TextRepo::new(&conn)
            .update_page_content(first, 1, "Häuser Haus", 2)
            .unwrap();
        let prepared = prepare_scan(&mut conn, model).unwrap();
        assert_eq!(prepared.pending.len(), 1);
        assert_eq!(prepared.pending[0].text_id, first);
        let output = LemmatizerOutput {
            entries: vec![
                TextLemmaEntry {
                    text_id: first,
                    entry: entry("häuser", "haus", "Haus", 2),
                },
                TextLemmaEntry {
                    text_id: first,
                    entry: entry("haus", "haus", "Haus", 1),
                },
            ],
            entities: Vec::new(),
        };
        apply_scan(&mut conn, prepared, output, model).unwrap();
        assert_eq!(
            load(&conn),
            vec![
                ("haus".into(), "Haus".into(), 1),
                ("häuser".into(), "Häuser".into(), 5),
            ]
        );
    }

    #[test]
    fn page_edit_with_same_word_count_changes_the_scan_fingerprint() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let imported =
            crate::services::import_text(&mut conn, "T", "Haus Baum", 150).unwrap();
        let model = "test-model";
        let prepared = prepare_scan(&mut conn, model).unwrap();
        assert_eq!(prepared.pending.len(), 1);
        let text_id = imported.text_id;
        let old_fingerprint = prepared.pending[0].fingerprint.clone();
        lemmas::record_text_scan(&conn, text_id, &old_fingerprint, model).unwrap();
        assert!(prepare_scan(&mut conn, model).unwrap().pending.is_empty());

        // Same two words, different order/content.
        let words = crate::services::text_import::update_page_text(
            &mut conn, text_id, 1, "Baum Haus",
        )
        .unwrap();
        assert_eq!(words, Some(2));
        // Recreate the old marker to prove the fingerprint detects the edit,
        // not just the deletion in update_page_text.
        lemmas::record_text_scan(&conn, text_id, &old_fingerprint, model).unwrap();
        let prepared = prepare_scan(&mut conn, model).unwrap();
        assert_eq!(prepared.pending.len(), 1);
        assert_ne!(prepared.pending[0].fingerprint, old_fingerprint);
    }

    #[test]
    fn apply_skips_missing_bases_until_the_base_exists() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let _haeuser = seed(&conn, "Häuser", Status::Known);
        lemmas::replace_all(
            &conn,
            &[
                LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 2,
                },
                LemmaIndexEntry {
                    surface_key: "haus".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 1,
                },
            ],
        )
        .unwrap();
        let summary = apply_index(&conn).unwrap();
        assert_eq!(summary.linked, 0);
        assert_eq!(summary.conflicts, 0);
        assert_eq!(summary.missing_base, 1);
        let repo = TermRepo::new(&conn);
        assert!(repo.find_by_lc("haus").unwrap().is_none());
        assert_eq!(repo.find_by_lc("häuser").unwrap().unwrap().parent_id, None);

        let _haus = seed(&conn, "Haus", Status::Known);
        let summary = apply_index(&conn).unwrap();
        assert_eq!(summary.linked, 1);
        let repo = TermRepo::new(&conn);
        let base = repo.find_by_lc("haus").unwrap().unwrap();
        assert_eq!(
            repo.find_by_lc("häuser").unwrap().unwrap().parent_id,
            Some(base.id)
        );
        assert_eq!(base.status, Status::Known);
    }

    #[test]
    fn apply_scan_marks_changed_text_dirty_for_library_refresh() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        let imported = crate::services::import_text(&mut conn, "T", "Häuser", 150).unwrap();
        crate::services::process_dirty_rows(&mut conn);
        assert!(crate::services::dirty_rows(&conn).unwrap().is_empty());

        let model = "test-model";
        let prepared = prepare_scan(&mut conn, model).unwrap();
        let output = LemmatizerOutput {
            entries: vec![TextLemmaEntry {
                text_id: imported.text_id,
                entry: LemmaIndexEntry {
                    surface_key: "häuser".into(),
                    lemma_key: "haus".into(),
                    lemma_display: "Haus".into(),
                    pos: Some("NOUN".into()),
                    hits: 1,
                },
            }],
            entities: Vec::new(),
        };
        apply_scan(&mut conn, prepared, output, model).unwrap();

        let rows = crate::services::dirty_rows(&conn).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text_id, imported.text_id);
        assert!(rows[0].stats_gen > 0);
        assert!(rows[0].difficulty_gen > 0);
    }
}