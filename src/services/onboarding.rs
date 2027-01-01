//! Onboarding guide book shown automatically when the library has no books.
//!
//! The guide is a regular text row with three pages so the reader, word panel,
//! status colors, keyboard shortcuts, and progress behave exactly like any
//! imported book. Its id is kept in `app_meta`; once the user imports a real
//! book the guide is removed from the library.

use anyhow::Result;
use rusqlite::{params, OptionalExtension};

use crate::repo::TextRepo;
use crate::services::text_import::{token_counts_for_drafts, PageDraft};
use crate::text::word_tokens;

pub const GUIDE_TITLE: &str = "Guide Book";
const GUIDE_META_KEY: &str = "onboarding_guide_text_id";

/// The only stored page content of the guide: the German story. English
/// instructions live in the reader template, so they are never parsed as
/// vocabulary, counted in stats, or marked known by "Page read".
pub const GUIDE_STORY: &str = "Die Katze wohnt in einem Haus. Der Hund wohnt auch in dem Haus. Die Katze schläft gern auf dem Sofa. Der Hund schläft gern auf dem Boden. Am Morgen scheint die Sonne in das Haus. Der Hund sieht einen Ball und bellt laut. Die Katze wacht auf und schaut den Hund an. Der Hund bringt den Ball zu der Katze. Die Katze spielt kurz mit dem Ball. Dann sind die Katze und der Hund müde. Jetzt schlafen die Katze und der Hund zusammen in der Sonne.";

pub const GUIDE_PAGES: [&str; 1] = [GUIDE_STORY];

fn stored_guide_id(conn: &rusqlite::Connection) -> Result<Option<i64>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM app_meta WHERE key = ?1",
            [GUIDE_META_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(raw.and_then(|value| value.parse().ok()))
}

fn clear_guide_id(conn: &rusqlite::Connection) -> Result<()> {
    conn.execute("DELETE FROM app_meta WHERE key = ?1", [GUIDE_META_KEY])?;
    Ok(())
}

/// Whether `text_id` is the onboarding Guide Book (affects reader styling).
pub fn is_guide_text(conn: &rusqlite::Connection, text_id: i64) -> Result<bool> {
    Ok(stored_guide_id(conn)? == Some(text_id))
}

fn create_guide(conn: &mut rusqlite::Connection) -> Result<i64> {
    let drafts: Vec<PageDraft> = GUIDE_PAGES
        .iter()
        .map(|content| PageDraft {
            content: (*content).to_string(),
            word_count: word_tokens(content).len() as i64,
            formats: None,
        })
        .collect();
    let token_counts = token_counts_for_drafts(&drafts);
    let pages: Vec<(String, i64)> = drafts
        .iter()
        .map(|draft| (draft.content.clone(), draft.word_count))
        .collect();

    let tx = conn.transaction()?;
    let text_id = TextRepo::new(&tx).create_with_pages(GUIDE_TITLE, "paste", &pages)?;
    TextRepo::new(&tx).replace_token_counts(text_id, &token_counts)?;
    crate::services::library_stats::mark_text_dirty(&tx, text_id, true, true)?;
    tx.execute(
        "INSERT INTO app_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![GUIDE_META_KEY, text_id.to_string()],
    )?;
    tx.commit()?;
    Ok(text_id)
}

/// Keeps the library consistent with onboarding:
/// - empty library -> create the Guide Book and return its id;
/// - only the guide exists -> keep it;
/// - any real book exists -> remove a leftover guide and return `None`.
pub fn sync_onboarding_guide(conn: &mut rusqlite::Connection) -> Result<Option<i64>> {
    if let Some(guide_id) = stored_guide_id(conn)? {
        let exists = TextRepo::new(&*conn).get(guide_id)?.is_some();
        if exists {
            let other_texts: i64 = conn.query_row(
                "SELECT COUNT(*) FROM texts WHERE id <> ?1",
                [guide_id],
                |row| row.get(0),
            )?;
            if other_texts > 0 {
                TextRepo::new(&*conn).delete(guide_id)?;
                clear_guide_id(conn)?;
                return Ok(None);
            }
            let pages = TextRepo::new(&*conn).page_contents(guide_id)?;
            let current = pages.len() == GUIDE_PAGES.len()
                && pages
                    .iter()
                    .zip(GUIDE_PAGES.iter())
                    .all(|(page, expected)| page == expected);
            if current {
                return Ok(Some(guide_id));
            }
            // Upgrade an older guide page layout/content to the current one.
            TextRepo::new(&*conn).delete(guide_id)?;
            clear_guide_id(conn)?;
        } else {
            clear_guide_id(conn)?;
        }
    }

    if TextRepo::new(&*conn).text_count()? > 0 {
        return Ok(None);
    }
    Ok(Some(create_guide(conn)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::import_text;

    #[test]
    fn guide_is_created_only_for_an_empty_library_and_reused() {
        let (_dir, pool) = crate::db::test_pool();
        let mut conn = pool.get().unwrap();

        let guide_id = sync_onboarding_guide(&mut conn).unwrap().expect("guide created");
        let text = TextRepo::new(&conn).get(guide_id).unwrap().unwrap();
        assert_eq!(text.title, GUIDE_TITLE);
        let pages = TextRepo::new(&conn).page_contents(guide_id).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0], GUIDE_STORY);
        assert!(pages[0].contains("Die Katze wohnt in einem Haus."));
        assert!(!pages[0].contains("Welcome to WordBytes"));
        // Only story words contribute to the guide's word count/token stats.
        let words = TextRepo::new(&conn).total_words(guide_id).unwrap();
        let expected = word_tokens(GUIDE_STORY).len() as i64;
        assert_eq!(words, expected);
        let counts = TextRepo::new(&conn).token_counts(guide_id).unwrap();
        assert!(counts.iter().any(|row| row.key == "katze"));
        assert!(counts.iter().all(|row| row.key != "wordbytes"));

        // Second call returns the same guide instead of creating another.
        assert_eq!(
            sync_onboarding_guide(&mut conn).unwrap(),
            Some(guide_id)
        );
        assert_eq!(TextRepo::new(&conn).text_count().unwrap(), 1);
    }

    #[test]
    fn importing_a_real_book_removes_the_guide() {
        let (_dir, pool) = crate::db::test_pool();
        let mut conn = pool.get().unwrap();
        let guide_id = sync_onboarding_guide(&mut conn).unwrap().unwrap();

        let imported = import_text(&mut conn, "Mein Buch", "Das Haus ist groß.", 150).unwrap();
        assert_eq!(sync_onboarding_guide(&mut conn).unwrap(), None);
        assert!(TextRepo::new(&conn).get(guide_id).unwrap().is_none());
        assert!(TextRepo::new(&conn).get(imported.text_id).unwrap().is_some());

        // Deleting the real book makes the guide appear again.
        TextRepo::new(&conn).delete(imported.text_id).unwrap();
        assert!(sync_onboarding_guide(&mut conn).unwrap().is_some());
    }

    #[test]
    fn deleted_guide_is_recreated_when_library_is_still_empty() {
        let (_dir, pool) = crate::db::test_pool();
        let mut conn = pool.get().unwrap();
        let first = sync_onboarding_guide(&mut conn).unwrap().unwrap();
        TextRepo::new(&conn).delete(first).unwrap();
        let second = sync_onboarding_guide(&mut conn).unwrap().unwrap();
        let text = TextRepo::new(&conn).get(second).unwrap().unwrap();
        assert_eq!(text.title, GUIDE_TITLE);
        assert_eq!(TextRepo::new(&conn).text_count().unwrap(), 1);
    }
}
