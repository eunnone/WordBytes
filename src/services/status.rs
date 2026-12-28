//! Applies a status to vocabulary keys, creating missing rows when needed.

use anyhow::anyhow;
use rusqlite::Connection;

use crate::models::Status;
use crate::repo::TermRepo;
use crate::services::families;
use crate::text::{normalize_key, normalize_text};

/// Sets one status for several (key, display) pairs in a single transaction.
/// Missing terms are created with that status and auto-linked when possible.
pub fn set_status_for_keys(
    conn: &mut Connection,
    entries: &[(String, String)],
    status: Status,
) -> anyhow::Result<usize> {
    let tx = conn.transaction()?;
    let repo = TermRepo::new(&tx);
    let mut changed = 0usize;
    for (key, display) in entries {
        let key = normalize_key(key);
        if key.is_empty() {
            continue;
        }
        match repo.find_by_lc(&key)? {
            Some(term) => {
                changed += families::set_status(&tx, term.id, status)?;
            }
            None => {
                let display = if display.trim().is_empty() {
                    normalize_text(&key)
                } else {
                    normalize_text(display)
                };
                repo.upsert_seed(&display, "", "", None, status, &[])?;
                let term = repo
                    .find_by_lc(&key)?
                    .ok_or_else(|| anyhow!("Vokabel {key} wurde nicht angelegt"))?;
                if let Err(error) = families::auto_link(&tx, term.id) {
                    tracing::warn!("Automatische Lemma-Verknüpfung fehlgeschlagen: {error:#}");
                }
                crate::services::library_stats::mark_family_dirty(&tx, term.id, true, false)?;
                changed += 1;
            }
        }
    }
    tx.commit()?;
    Ok(changed)
}
