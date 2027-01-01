//! Index guardrails: the hot reader/vocabulary lookups must keep using
//! their indexes. (The former ignored 100k-term timing benchmarks were
//! removed: ignored tests rot silently and never run in CI.)

use wordbytes::db::{self, Pool};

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

/// Merged from `term_lookup_uses_the_text_lc_index`,
/// `compound_part_lookup_uses_the_text_lc_index` and
/// `frequency_query_uses_the_partial_frequency_index`.
#[test]
fn hot_lookups_use_their_indexes() {
    let (_d, pool) = setup_seeded(1_000);
    let conn = pool.get().unwrap();
    let cases: &[(&str, &str, &[&str], &[&str])] = &[
        (
            "term lookup by text_lc",
            "EXPLAIN QUERY PLAN SELECT id, text_lc, meaning, status FROM terms WHERE text_lc IN (?1)",
            &["haus"],
            &["USING INDEX idx_terms_text_lc_pos", "USING COVERING INDEX idx_terms_text_lc_pos"],
        ),
        (
            "compound part lookup by text_lc",
            "EXPLAIN QUERY PLAN
             SELECT t.text_lc, t.text,
                    COALESCE(NULLIF(t.meaning, ''), b.meaning, '') AS meaning,
                    t.status,
                    COALESCE(t.frequency_rank, b.frequency_rank) AS frequency_rank
               FROM terms t
               LEFT JOIN terms b ON b.id = t.parent_id
              WHERE t.text_lc IN (?1)",
            &["haus"],
            &["USING INDEX idx_terms_text_lc_pos", "USING COVERING INDEX idx_terms_text_lc_pos"],
        ),
        (
            "frequency list by partial index",
            "EXPLAIN QUERY PLAN
             SELECT id, text, text_lc, frequency_rank, status, meaning
               FROM terms INDEXED BY idx_terms_frequency
              WHERE frequency_rank IS NOT NULL AND parent_id IS NULL
              ORDER BY frequency_rank ASC, id ASC
              LIMIT 50",
            &[],
            &["idx_terms_frequency"],
        ),
    ];
    for (case, sql, params, expected) in cases {
        let plan: Vec<String> = conn
            .prepare(sql)
            .unwrap()
            .query_map(rusqlite::params_from_iter(params.iter().copied()), |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let joined = plan.join("\n");
        assert!(
            expected.iter().any(|needle| joined.contains(needle)),
            "{case}: expected one of {expected:?} in plan:\n{joined}"
        );
    }
}
