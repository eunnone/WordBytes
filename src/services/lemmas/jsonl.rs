//! Wire protocol between WordBytes and the Python lemmatizer script:
//! one JSON object per line in both directions (see the header of
//! `scripts/lemmatize.py`).

use std::collections::BTreeMap;

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;

use crate::repo::lemmas::{LemmaIndexEntry, TextEntityEntry, TextLemmaEntry};
use crate::text::{canonical_lemma_display, normalize_key};

/// Protocol version of the JSONL contract. Bump together with the
/// header comment in `scripts/lemmatize.py` when fields change.
pub(crate) const PROTOCOL_VERSION: &str = "2";

#[derive(Debug, Deserialize)]
struct RawEntry {
    #[serde(default)]
    text_id: Option<i64>,
    surface: String,
    lemma: String,
    lemma_key: String,
    #[serde(default)]
    pos: Option<String>,
    #[serde(default)]
    ent_type: Option<String>,
    #[serde(default)]
    ent_hits: Option<i64>,
    #[serde(default)]
    hits: i64,
    #[serde(default)]
    protocol_version: Option<String>,
}

fn check_protocol(raw: &RawEntry, line_number: usize) -> Result<()> {
    let Some(version) = raw.protocol_version.as_deref() else {
        return Err(anyhow!(
            "Lemma-Zeile {} enthält keine Protokollversion, erwartet wird {:?}",
            line_number + 1,
            PROTOCOL_VERSION
        ));
    };
    if version.trim() != PROTOCOL_VERSION {
        return Err(anyhow!(
            "Lemma-Zeile {} nutzt Protokollversion {:?}, erwartet wird {:?}",
            line_number + 1,
            version.trim(),
            PROTOCOL_VERSION
        ));
    }
    Ok(())
}

fn entry_from_raw(raw: RawEntry) -> Option<LemmaIndexEntry> {
    let surface_key = normalize_key(&raw.surface);
    let lemma_key = if raw.lemma_key.trim().is_empty() {
        normalize_key(&raw.lemma)
    } else {
        normalize_key(&raw.lemma_key)
    };
    if surface_key.is_empty() || lemma_key.is_empty() {
        return None;
    }
    let pos = raw
        .pos
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    // The display form is derived from the normalized key and POS so it is
    // independent of token order and source casing.
    let lemma_display = canonical_lemma_display(&lemma_key, pos.as_deref());
    Some(LemmaIndexEntry {
        surface_key,
        lemma_key,
        lemma_display,
        pos,
        hits: raw.hits.max(1),
    })
}

fn merge_entry(
    map: &mut BTreeMap<(String, String, String), LemmaIndexEntry>,
    entry: LemmaIndexEntry,
) {
    let key = (
        entry.surface_key.clone(),
        entry.lemma_key.clone(),
        entry.pos.clone().unwrap_or_default(),
    );
    match map.entry(key) {
        std::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(entry);
        }
        std::collections::btree_map::Entry::Occupied(mut slot) => {
            slot.get_mut().hits += entry.hits;
        }
    }
}

/// Reads the Python script's JSONL output without text assignment.
/// Normalized duplicate rows are merged defensively.
pub fn parse_index_jsonl(output: &str) -> Result<Vec<LemmaIndexEntry>> {
    let mut entries = BTreeMap::new();
    for (line_number, line) in output.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawEntry = serde_json::from_str(line)
            .with_context(|| format!("Lemma-Zeile {} ist ungültig", line_number + 1))?;
        check_protocol(&raw, line_number)?;
        if let Some(entry) = entry_from_raw(raw) {
            merge_entry(&mut entries, entry);
        }
    }
    Ok(entries.into_values().collect())
}

/// Reads the JSONL output with the associated text ID.
pub fn parse_text_index_jsonl(output: &str) -> Result<Vec<TextLemmaEntry>> {
    let mut entries: BTreeMap<(i64, String, String, String), TextLemmaEntry> = BTreeMap::new();
    for (line_number, line) in output.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawEntry = serde_json::from_str(line)
            .with_context(|| format!("Lemma-Zeile {} ist ungültig", line_number + 1))?;
        check_protocol(&raw, line_number)?;
        let text_id = raw
            .text_id
            .ok_or_else(|| anyhow!("Lemma-Zeile {} enthält keine text_id", line_number + 1))?;
        if let Some(entry) = entry_from_raw(raw) {
            let key = (
                text_id,
                entry.surface_key.clone(),
                entry.lemma_key.clone(),
                entry.pos.clone().unwrap_or_default(),
            );
            match entries.entry(key) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(TextLemmaEntry { text_id, entry });
                }
                std::collections::btree_map::Entry::Occupied(mut slot) => {
                    slot.get_mut().entry.hits += entry.hits;
                }
            }
        }
    }
    Ok(entries.into_values().collect())
}

/// Reads entries and named-entity labels from one stdout pass. Both maps
/// keep the same defensive duplicate merging as the single-purpose parsers.
pub fn parse_text_output_jsonl(
    output: &str,
) -> Result<(Vec<TextLemmaEntry>, Vec<TextEntityEntry>)> {
    let mut entries: BTreeMap<(i64, String, String, String), TextLemmaEntry> = BTreeMap::new();
    let mut entities: BTreeMap<(i64, String, String), TextEntityEntry> = BTreeMap::new();
    for (line_number, line) in output.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawEntry = serde_json::from_str(line)
            .with_context(|| format!("Lemma-Zeile {} ist ung?ltig", line_number + 1))?;
        check_protocol(&raw, line_number)?;
        let text_id = raw
            .text_id
            .ok_or_else(|| anyhow!("Lemma-Zeile {} enth?lt keine text_id", line_number + 1))?;

        let ent_type = raw
            .ent_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if let Some(ent_type) = ent_type {
            let surface_key = normalize_key(&raw.surface);
            if !surface_key.is_empty() {
                // Newer scripts report entity occurrence counts in `ent_hits`;
                // older fixtures only carry total token `hits`.
                let entity_hits = raw.ent_hits.unwrap_or(raw.hits).max(1);
                let key = (text_id, surface_key.clone(), ent_type.to_string());
                match entities.entry(key) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(TextEntityEntry {
                            text_id,
                            surface_key,
                            ent_type: ent_type.to_string(),
                            hits: entity_hits,
                        });
                    }
                    std::collections::btree_map::Entry::Occupied(mut slot) => {
                        slot.get_mut().hits += entity_hits;
                    }
                }
            }
        }

        if let Some(entry) = entry_from_raw(raw) {
            let key = (
                text_id,
                entry.surface_key.clone(),
                entry.lemma_key.clone(),
                entry.pos.clone().unwrap_or_default(),
            );
            match entries.entry(key) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert(TextLemmaEntry { text_id, entry });
                }
                std::collections::btree_map::Entry::Occupied(mut slot) => {
                    slot.get_mut().entry.hits += entry.hits;
                }
            }
        }
    }
    Ok((entries.into_values().collect(), entities.into_values().collect()))
}

/// Reads the JSONL output and keeps only the named-entity labels.
/// Normalized duplicate rows are merged defensively.
pub fn parse_text_entities_jsonl(output: &str) -> Result<Vec<TextEntityEntry>> {
    let mut entries: BTreeMap<(i64, String, String), TextEntityEntry> = BTreeMap::new();
    for (line_number, line) in output.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawEntry = serde_json::from_str(line)
            .with_context(|| format!("Lemma-Zeile {} ist ungültig", line_number + 1))?;
        check_protocol(&raw, line_number)?;
        let text_id = raw
            .text_id
            .ok_or_else(|| anyhow!("Lemma-Zeile {} enthält keine text_id", line_number + 1))?;
        let Some(ent_type) = raw.ent_type.map(|value| value.trim().to_string()) else {
            continue;
        };
        if ent_type.is_empty() {
            continue;
        }
        let surface_key = normalize_key(&raw.surface);
        if surface_key.is_empty() {
            continue;
        }
        // Newer scripts report the count of actual entity occurrences in
        // `ent_hits`; older fixtures/outputs only carry total token `hits`.
        let entity_hits = raw.ent_hits.unwrap_or(raw.hits).max(1);
        let key = (text_id, surface_key.clone(), ent_type.clone());
        match entries.entry(key) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(TextEntityEntry {
                    text_id,
                    surface_key,
                    ent_type,
                    hits: entity_hits,
                });
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                slot.get_mut().hits += entity_hits;
            }
        }
    }
    Ok(entries.into_values().collect())
}