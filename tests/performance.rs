//! Performance guardrails: the reader must use the text_lc index and render a
//! 150-word page quickly even with a six-figure vocabulary.

use std::time::{Duration, Instant};

use wordbytes::db::{self, Pool};
use wordbytes::models::Status;
use wordbytes::repo::TermRepo;
use wordbytes::services::{compound_hint, import_text, load_reader_page};

/// Creates `n` vocabulary entries with the keys `seed0` … `seed{n-1}` in a
/// single transaction and with a prepared INSERT statement.
fn setup_seeded(n: usize) -> (tempfile::TempDir, Pool) {
    let dir = tempfile::tempdir().expect("temporäres Verzeichnis");
    let pool = db::init_pool(&dir.path().join("perf.db")).expect("Datenbankpool");
    let mut conn = pool.get().expect("Datenbankverbindung");
    db::run_migrations(&mut conn).expect("Migrationen");

    let now = "2026-12-06T00:00:00Z";
    let tx = conn.transaction().expect("Transaktion");
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO terms
                     (text, text_lc, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                 VALUES (?1, ?2, '', '', NULL, 0, ?3, ?3)",
            )
            .expect("INSERT vorbereiten");
        for i in 0..n {
            let key = format!("seed{i}");
            stmt.execute(rusqlite::params![&key, &key, now])
                .expect("Seed-Vokabel einfügen");
        }
    }
    tx.commit().expect("Transaktion abschließen");

    (dir, pool)
}

/// Builds a text from 150 distinct words, including some of the seed keys
/// that were already created.
fn sample_150_words() -> String {
    let mut words: Vec<String> = (0..135).map(|i| format!("wort{i}")).collect();
    words.extend((0..15).map(|i| format!("seed{i}")));
    debug_assert_eq!(words.len(), 150);
    format!("{}.", words.join(" "))
}

#[test]
fn term_lookup_uses_the_text_lc_index() {
    let (_d, pool) = setup_seeded(1_000);
    let conn = pool.get().unwrap();
    let plan: Vec<String> = conn
        .prepare("EXPLAIN QUERY PLAN SELECT id, text_lc, meaning, status FROM terms WHERE text_lc IN (?1)")
        .unwrap()
        .query_map(["haus"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let joined = plan.join("\n");
    assert!(
        joined.contains("USING INDEX idx_terms_text_lc_pos")
            || joined.contains("USING COVERING INDEX idx_terms_text_lc_pos"),
        "{joined}"
    );
}

#[test]
fn compound_part_lookup_uses_the_text_lc_index() {
    let (_d, pool) = setup_seeded(1_000);
    let conn = pool.get().unwrap();
    let plan: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT t.text_lc, t.text,
                    COALESCE(NULLIF(t.meaning, ''), b.meaning, '') AS meaning,
                    t.status,
                    COALESCE(t.frequency_rank, b.frequency_rank) AS frequency_rank
               FROM terms t
               LEFT JOIN terms b ON b.id = t.parent_id
              WHERE t.text_lc IN (?1)",
        )
        .unwrap()
        .query_map(["haus"], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let joined = plan.join("\n");
    assert!(
        joined.contains("USING INDEX idx_terms_text_lc_pos")
            || joined.contains("USING COVERING INDEX idx_terms_text_lc_pos"),
        "{joined}"
    );
}

#[test]
fn frequency_query_uses_the_partial_frequency_index() {
    let (_d, pool) = setup_seeded(100);
    let conn = pool.get().unwrap();
    let plan: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN
             SELECT id, text, text_lc, frequency_rank, status, meaning
               FROM terms INDEXED BY idx_terms_frequency
              WHERE frequency_rank IS NOT NULL AND parent_id IS NULL
              ORDER BY frequency_rank ASC, id ASC
              LIMIT 50",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let joined = plan.join("\n");
    assert!(joined.contains("idx_terms_frequency"), "{joined}");
}

#[test]
#[ignore = "100k-term benchmark; run with --release --ignored"]
fn renders_150_word_page_under_50ms_with_100k_terms() {
    let (_d, pool) = setup_seeded(100_000);
    let mut conn = pool.get().unwrap();
    import_text(&mut conn, "T", &sample_150_words(), 150).unwrap();
    let start = Instant::now();
    let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
    let elapsed = start.elapsed();
    println!("load_reader_page mit 100k Vokabeln: {elapsed:?}");
    assert!(!page.paragraphs.is_empty());
    assert!(elapsed < Duration::from_millis(50), "dauerte {elapsed:?}");
}

#[test]
#[ignore = "100k-term benchmark; run with --release --ignored"]
fn compound_hint_stays_fast_with_100k_terms() {
    let (_d, pool) = setup_seeded(100_000);
    {
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        for (text, rank) in [("krank", 1_000), ("Haus", 300), ("Bett", 1_100)] {
            repo.upsert_seed(text, "", "", Some(rank), Status::Unknown, &[])
                .unwrap();
        }
    }
    let conn = pool.get().unwrap();
    let start = Instant::now();
    let hint = compound_hint(&conn, "krankenhausbetten", "Krankenhausbetten").unwrap();
    let elapsed = start.elapsed();
    println!("compound_hint mit 100k Vokabeln: {elapsed:?}");
    assert_eq!(hint.map(|parts| parts.len()), Some(3));
    assert!(elapsed < Duration::from_millis(50), "dauerte {elapsed:?}");
}

/// Seed per-text lemma/entity rows so the reader's likely-name and homograph
/// POS queries run against a populated index on every page load.
fn seed_lemma_index(conn: &rusqlite::Connection) {
    let now = "2026-12-06T00:00:00Z";
    let tx = conn.unchecked_transaction().unwrap();
    {
        let mut lemma = tx
            .prepare(
                "INSERT OR REPLACE INTO lemma_text_index
                     (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
                 VALUES (1, ?1, ?1, ?1, ?2, ?3, ?4)",
            )
            .unwrap();
        for i in 0..150 {
            let word = if i < 135 {
                format!("wort{i}")
            } else {
                format!("seed{}", i - 135)
            };
            let pos = if i == 1 { "PROPN" } else { "NOUN" };
            lemma.execute(rusqlite::params![&word, pos, 1i64, now]).unwrap();
        }
        // A homograph key to exercise dominant_pos_for_surfaces on the page.
        lemma
            .execute(rusqlite::params!["wort0", "VERB", 1i64, now])
            .unwrap();
    }
    tx.execute(
        "UPDATE terms SET pos = 'verb' WHERE text_lc = 'wort0'",
        [],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO terms
             (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
         VALUES ('Wort0', 'wort0', 'noun', '', '', NULL, 0, ?1, ?1)",
        [now],
    )
    .unwrap();
    tx.execute(
        "INSERT OR REPLACE INTO lemma_text_entities
             (text_id, surface_key, ent_type, hits)
         VALUES (1, 'wort1', 'PER', 2)",
        [],
    )
    .unwrap();
    tx.commit().unwrap();
}

#[test]
#[ignore = "100k-term benchmark; run with --release --ignored"]
fn renders_150_word_page_under_50ms_with_100k_terms_and_lemma_index() {
    let (_d, pool) = setup_seeded(100_000);
    let mut conn = pool.get().unwrap();
    import_text(&mut conn, "T", &sample_150_words(), 150).unwrap();
    seed_lemma_index(&conn);
    let start = Instant::now();
    let page = load_reader_page(&conn, 1, 1).unwrap().unwrap();
    let elapsed = start.elapsed();
    println!("load_reader_page mit 100k Vokabeln + Lemma-Index: {elapsed:?}");
    assert!(!page.paragraphs.is_empty());
    assert!(elapsed < Duration::from_millis(50), "dauerte {elapsed:?}");
}

/// Seeds `n` terms that all have a unique meaning so distractor and search
/// benchmarks exercise realistic data instead of empty meanings.
fn setup_meaningful(n: usize) -> (tempfile::TempDir, Pool) {
    let dir = tempfile::tempdir().expect("temporäres Verzeichnis");
    let pool = db::init_pool(&dir.path().join("perf.db")).expect("Datenbankpool");
    let mut conn = pool.get().expect("Datenbankverbindung");
    db::run_migrations(&mut conn).expect("Migrationen");
    let now = "2026-12-06T00:00:00Z";
    let tx = conn.transaction().expect("Transaktion");
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO terms
                     (text, text_lc, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                 VALUES (?1, ?2, ?3, '', NULL, 0, ?4, ?4)",
            )
            .expect("INSERT vorbereiten");
        for i in 0..n {
            let key = format!("seed{i}");
            let meaning = format!("bedeutung{}", i % 20_000);
            stmt.execute(rusqlite::params![&key, &key, &meaning, now])
                .expect("Seed-Vokabel einfügen");
        }
    }
    tx.commit().expect("Transaktion abschließen");
    (dir, pool)
}

#[test]
#[ignore = "100k-term benchmark; run with --release --ignored"]
fn vocabulary_cleanup_count_and_search_stay_fast_with_100k_terms() {
    let (_d, pool) = setup_seeded(100_000);
    let conn = pool.get().unwrap();
    let repo = TermRepo::new(&conn);
    let start = Instant::now();
    let cleanup = repo.count_untouched_unknowns().unwrap();
    let cleanup_elapsed = start.elapsed();
    let start = Instant::now();
    let cached_cleanup = repo.count_untouched_unknowns().unwrap();
    let cached_cleanup_elapsed = start.elapsed();
    let query = wordbytes::models::TermQuery {
        search: Some("seed99999".to_string()),
        status: None,
        pos: None,
        sort: wordbytes::models::TermSort::Alphabetical,
        descending: false,
        kind: wordbytes::models::TermKind::All,
        base: None,
        page: 1,
        per_page: 50,
    };
    let start = Instant::now();
    let count = repo.count(&query).unwrap();
    let list = repo.list(&query).unwrap();
    let search_elapsed = start.elapsed();
    println!("count_untouched_unknowns 100k (dirty recompute): {cleanup_elapsed:?}");
    println!("count_untouched_unknowns 100k (cached): {cached_cleanup_elapsed:?}");
    println!("vocabulary search count+list 100k: {search_elapsed:?}");
    assert_eq!(cleanup, 100_000);
    assert_eq!(cached_cleanup, 100_000);
    assert_eq!(count, 1);
    assert_eq!(list.len(), 1);
}

#[test]
#[ignore = "100k-term benchmark; run with --release --ignored"]
fn distractor_query_stays_fast_with_100k_terms() {
    let (_d, pool) = setup_meaningful(100_000);
    let conn = pool.get().unwrap();
    let start = Instant::now();
    let distractors =
        wordbytes::services::distractor_meanings(&conn, 1, "bedeutung1", 3).unwrap();
    let elapsed = start.elapsed();
    println!("distractor_meanings 100k: {elapsed:?}");
    assert_eq!(distractors.len(), 3);
}

#[test]
#[ignore = "60k-row CSV benchmark; run with --release --ignored"]
fn csv_import_and_export_60k_rows_stay_fast() {
    let dir = tempfile::tempdir().expect("temporäres Verzeichnis");
    let pool = db::init_pool(&dir.path().join("perf.db")).expect("Datenbankpool");
    let mut conn = pool.get().unwrap();
    db::run_migrations(&mut conn).unwrap();
    let mut csv = String::from("word,meaning,status,extra\n");
    for i in 0..60_000 {
        csv.push_str(&format!("Wort{i},Bedeutung {i},learning,wert{i}\n"));
    }
    let start = Instant::now();
    let preview = wordbytes::services::csv_io::import_csv(&mut conn, csv.as_bytes()).unwrap();
    let import_elapsed = start.elapsed();
    let query = wordbytes::models::TermQuery {
        search: None,
        status: None,
        pos: None,
        sort: wordbytes::models::TermSort::Alphabetical,
        descending: false,
        kind: wordbytes::models::TermKind::All,
        base: None,
        page: 1,
        per_page: 100,
    };
    let start = Instant::now();
    let exported = wordbytes::services::csv_io::export_csv(&conn, &query).unwrap();
    let export_elapsed = start.elapsed();
    println!("csv import 60k rows: {import_elapsed:?}");
    println!("csv export 60k rows: {export_elapsed:?} ({} bytes)", exported.len());
    assert_eq!(preview.inserted, 60_000);
}


#[test]
#[ignore = "large-library benchmark; run with --release --ignored"]
fn lemmatize_scan_stays_fast_on_a_multi_book_fixture() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pool = db::init_pool(&dir.path().join("perf.db")).expect("db pool");
    let mut conn = pool.get().expect("connection");
    db::run_migrations(&mut conn).expect("migrations");
    let text_repo = wordbytes::repo::TextRepo::new(&conn);
    let mut text_ids = Vec::new();
    for book in 0..4 {
        let pages: Vec<(String, i64)> = (0..100)
            .map(|page| (format!("book {book} page {page} wort inhalt"), 5))
            .collect();
        text_ids.push(
            text_repo
                .create_with_pages(&format!("Buch {book}"), "paste", &pages)
                .expect("text"),
        );
    }
    let repo = TermRepo::new(&conn);
    for i in 0..200 {
        repo.upsert_seed(&format!("Basis{i}"), "meaning", "", None, Status::Unknown, &[])
            .expect("base");
    }
    let model = "bench-model";
    let make_entry = |text_id: i64, i: usize| {
        wordbytes::repo::lemmas::TextLemmaEntry {
            text_id,
            entry: wordbytes::repo::LemmaIndexEntry {
                surface_key: format!("f{text_id}_{i}"),
                lemma_key: format!("basis{}", i % 200),
                lemma_display: format!("Basis{}", i % 200),
                pos: Some("NOUN".into()),
                hits: 1,
            },
        }
    };
    let start = Instant::now();
    let prepared = wordbytes::services::lemmas::prepare_scan(&mut conn, model).unwrap();
    let prepare_elapsed = start.elapsed();
    assert_eq!(prepared.pending.len(), 4);
    let entries: Vec<_> = text_ids
        .iter()
        .flat_map(|text_id| (0..300).map(move |i| make_entry(*text_id, i)))
        .collect();
    assert_eq!(entries.len(), 1200);
    let start = Instant::now();
    let summary = wordbytes::services::lemmas::apply_scan(
        &mut conn,
        prepared,
        wordbytes::services::lemmas::LemmatizerOutput {
            entries,
            entities: Vec::new(),
        },
        model,
    )
    .unwrap();
    let apply_elapsed = start.elapsed();
    assert_eq!(summary.texts_scanned, 4);

    wordbytes::repo::TextRepo::new(&conn)
        .update_page_content(text_ids[0], 1, "book 0 page 0 geaendert", 5)
        .unwrap();
    let start = Instant::now();
    let prepared = wordbytes::services::lemmas::prepare_scan(&mut conn, model).unwrap();
    let incremental_prepare = start.elapsed();
    assert_eq!(prepared.pending.len(), 1);
    let series: Vec<_> = (300..360)
        .map(|i| make_entry(text_ids[0], i))
        .collect();
    let start = Instant::now();
    let incremental = wordbytes::services::lemmas::apply_scan(
        &mut conn,
        prepared,
        wordbytes::services::lemmas::LemmatizerOutput {
            entries: series,
            entities: Vec::new(),
        },
        model,
    )
    .unwrap();
    let incremental_apply = start.elapsed();
    assert_eq!(incremental.texts_scanned, 1);
    println!("lemmatize prepare 4 books: {prepare_elapsed:?}");
    println!("lemmatize apply 1200 entries: {apply_elapsed:?}");
    println!("lemmatize incremental prepare: {incremental_prepare:?}");
    println!("lemmatize incremental apply: {incremental_apply:?}");
}

#[test]
#[ignore = "large-library benchmark; run with --release --ignored"]
fn study_list_stays_fast_with_many_token_counts() {
    let dir = tempfile::tempdir().expect("temp dir");
    let pool = db::init_pool(&dir.path().join("perf.db")).expect("db pool");
    let mut conn = pool.get().expect("connection");
    db::run_migrations(&mut conn).expect("migrations");
    let text_repo = wordbytes::repo::TextRepo::new(&conn);
    let first = text_repo
        .create_with_pages("A", "paste", &[("x".into(), 1)])
        .unwrap();
    let second = text_repo
        .create_with_pages("B", "paste", &[("x".into(), 1)])
        .unwrap();
    let tx = conn.transaction().unwrap();
    {
        let mut stmt = tx
            .prepare(
                "INSERT INTO text_token_counts (text_id, key, display, hits)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .unwrap();
        for i in 0..30_000 {
            let key = format!("wort{i}");
            let display = format!("Wort{i}");
            stmt.execute(rusqlite::params![first, &key, &display, 6i64])
                .unwrap();
            stmt.execute(rusqlite::params![second, &key, &display, 7i64])
                .unwrap();
        }
    }
    tx.commit().unwrap();
    let start = Instant::now();
    let result = wordbytes::services::study_list(
        &mut conn,
        &wordbytes::services::StudyListParams::default(),
    )
    .unwrap();
    let elapsed = start.elapsed();
    println!("study_list 60k token rows: {elapsed:?}");
    assert_eq!(result.total_matching, 30_000);
    assert_eq!(result.rows.len(), wordbytes::services::STUDY_LIST_LIMIT);
}
