//! Undo history for status changes: each bulk or quick status operation
//! records the affected family roots with their previous status so the
//! most recent change can be reverted via POST /undo.

use rusqlite::{params, OptionalExtension};

use crate::db::Result;
use crate::models::Status;

/// One recorded status change: family-root term IDs with prior status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub id: i64,
    pub action: String,
    pub created_at: String,
    pub entries: Vec<(i64, Status)>,
}

/// Repository for the status-change undo history. Only the latest 20
/// actions are kept.
pub struct HistoryRepo<'a> {
    conn: &'a rusqlite::Connection,
}

impl<'a> HistoryRepo<'a> {
    /// Binds the repository to a borrowed connection (or a transaction).
    pub fn new(conn: &'a rusqlite::Connection) -> Self {
        Self { conn }
    }

    /// Records a status change. Returns the history ID, or 0 for an empty
    /// snapshot (nothing to undo).
    pub fn record(&self, action: &str, entries: &[(i64, Status)]) -> Result<i64> {
        if entries.is_empty() {
            return Ok(0);
        }
        let payload = serde_json::json!(entries
            .iter()
            .map(|(term_id, status)| (term_id, status.as_i32()))
            .collect::<Vec<_>>())
        .to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        self.conn.execute(
            "INSERT INTO status_history (action, created_at, payload) VALUES (?1, ?2, ?3)",
            params![action, now, payload],
        )?;
        self.conn.execute(
            "DELETE FROM status_history
              WHERE id <= (SELECT id FROM status_history ORDER BY id DESC LIMIT 1 OFFSET 20)",
            [],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The most recently recorded status change, if any.
    pub fn latest(&self) -> Result<Option<HistoryEntry>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, action, created_at, payload FROM status_history ORDER BY id DESC LIMIT 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, action, created_at, payload)) = row else {
            return Ok(None);
        };
        let raw: Vec<(i64, i32)> = match serde_json::from_str(&payload) {
            Ok(raw) => raw,
            Err(error) => {
                tracing::warn!("status_history entry {id} has a corrupt payload: {error}");
                Vec::new()
            }
        };
        let entries = raw
            .into_iter()
            .map(|(term_id, status)| (term_id, Status::from_i32(status).unwrap_or(Status::Unknown)))
            .collect();
        Ok(Some(HistoryEntry {
            id,
            action,
            created_at,
            entries,
        }))
    }

    /// Deletes a history entry (after it has been undone).
    pub fn delete(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM status_history WHERE id = ?1", [id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_latest_delete_roundtrip() {
        let (_d, pool) = crate::db::test_pool();
        let conn = pool.get().unwrap();
        let repo = HistoryRepo::new(&conn);
        assert!(repo.latest().unwrap().is_none());
        assert_eq!(repo.record("bulk", &[]).unwrap(), 0);
        let id = repo
            .record("bulk", &[(7, Status::Known), (9, Status::Learning)])
            .unwrap();
        let latest = repo.latest().unwrap().unwrap();
        assert_eq!(latest.id, id);
        assert_eq!(latest.action, "bulk");
        assert_eq!(
            entries(&latest),
            vec![(7, Status::Known), (9, Status::Learning)]
        );
        repo.delete(id).unwrap();
        assert!(repo.latest().unwrap().is_none());
    }

    fn entries(entry: &HistoryEntry) -> Vec<(i64, Status)> {
        entry.entries.clone()
    }
}
