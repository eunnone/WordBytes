mod common;

use axum::http::StatusCode;
use common::{get, post_form, send, test_app_with_lang};
use wordbytes::i18n::Lang;
use wordbytes::models::Status;
use wordbytes::repo::TermRepo;
use wordbytes::services::import_text;
use wordbytes::web::router;

#[tokio::test]
async fn lab_landing_page_renders_tool_buttons() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state), get("/lab")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Study Lab"), "body: {body}");
    assert!(!body.contains("href=\"/lab/study-list\""), "study list left the lab: {body}");
    assert!(body.contains("data-nav=\"study-list\" href=\"/study-list\"") || body.contains("href=\"/study-list\" data-nav=\"study-list\""), "study list nav entry missing: {body}");
    assert!(
        !body.contains("href=\"/lab/frequency\""),
        "frequency is no longer part of Lab: {body}"
    );
    assert!(body.contains("href=\"/lab/review\""), "body: {body}");
    assert!(body.contains("href=\"/lab/anki-export\""), "body: {body}");
    assert!(body.contains("href=\"/lab\""), "body: {body}");

    let t = test_app_with_lang(Lang::De).await;
    let (_s, _h, body) = send(router(t.state), get("/lab")).await;
    assert!(body.contains("Lernlabor"), "body: {body}");
    assert!(!body.contains("Lernliste öffnen"), "study list card left the lab: {body}");
    assert!(body.contains("href=\"/study-list\""), "study list nav entry missing: {body}");
}

#[tokio::test]
async fn study_list_aggregates_books_filters_unknown_and_updates_status() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "A",
            "Der Hund bellt. Der Hund läuft. Die Katze schläft.",
            150,
        )
        .unwrap();
        import_text(&mut conn, "B", "Der Hund und der Baum.", 150).unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Hund", "dog", "", None, Status::Known, &[])
            .unwrap();
    }
    let (status, _h, body) = send(router(t.state.clone()), get("/study-list")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Study List"), "body: {body}");
    assert!(body.contains("name=\"min\" min=\"1\" step=\"1\" value=\"10\""), "default minimum hits should be 10: {body}");
    assert!(body.contains("No matching words"), "low-count samples hidden by default: {body}");

    let (status, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?min=1"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Katze"), "body: {body}");
    assert!(body.contains("Baum"), "body: {body}");
    assert!(
        !body.contains(">Hund</button>"),
        "known word hidden: {body}"
    );

    let (status, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?status=all&sort=word&min=1"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains(">Hund</button>"), "body: {body}");

    let (status, _h, body) = send(
        router(t.state.clone()),
        get("/study-list?names=all&min=1"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("name=\"names\""), "body: {body}");

    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form("/study-list/status", "key=baum&text=Baum&status=2"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/study-list");
    let conn = t.state.pool.get().unwrap();
    let tree = TermRepo::new(&conn).find_by_lc("baum").unwrap().unwrap();
    assert_eq!(tree.status, Status::Known);

    // The old Lab URL redirects to the promoted page.
    let (status, headers, _body) = send(router(t.state.clone()), get("/lab/study-list")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/study-list");
}

#[tokio::test]
async fn frequency_page_orders_words_groups_by_500_and_filters_by_status() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let mut conn = t.state.pool.get().unwrap();
        let tx = conn.transaction().unwrap();
        for index in (1..=501).rev() {
            let status = match index % 4 {
                0 => 2, // known
                1 => 0, // unknown
                2 => 1, // learning
                _ => 3, // ignored
            };
            let meaning = if index == 1 { "house" } else { "" };
            tx.execute(
                "INSERT INTO terms
                    (text, text_lc, pos, meaning, example_sentence, frequency_rank, status, created_at, updated_at)
                 VALUES (?1, ?2, '', ?5, '', ?3, ?4, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                rusqlite::params![
                    format!("Wort{index}"),
                    format!("wort{index}"),
                    index as i64,
                    status,
                    meaning
                ],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }

    let (status, headers, _body) = send(router(t.state.clone()), get("/lab/frequency")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/vocabulary/frequency");

    let (status, _h, body) = send(router(t.state.clone()), get("/vocabulary/frequency")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Most frequent words"), "body: {body}");
    assert!(body.contains("id=\"vocab-tabs\""), "body: {body}");
    assert!(body.contains("href=\"/vocabulary/frequency\" aria-current=\"page\""), "body: {body}");
    assert!(body.contains("data-frequency-search"), "body: {body}");
    assert!(body.contains("data-status-filter=\"learning\""), "body: {body}");
    assert_eq!(body.matches("data-frequency-group").count(), 2, "501 words in two 500-word groups");
    assert!(body.contains("Top 1–500"), "body: {body}");
    assert!(body.contains("Top 501–501"), "body: {body}");
    let first = body.find("Wort1<").unwrap();
    let second = body.find("Wort2<").unwrap();
    let last = body.find("Wort501<").unwrap();
    assert!(first < second && second < last, "words ordered by rank ascending");
    assert!(body.contains("frequency-word status-known"), "body: {body}");
    assert!(body.contains("frequency-word status-learning"), "body: {body}");
    assert!(body.contains("frequency-word status-unknown"), "body: {body}");
    assert!(body.contains("frequency-word status-ignored"), "body: {body}");
    assert!(body.contains("data-panel-url=\"/terms/"), "body: {body}");
    assert!(body.contains("data-meaning=\"house\""), "body: {body}");
    assert!(body.contains("title=\"house\""), "body: {body}");
    assert!(body.contains("id=\"shortcut-config\""), "body: {body}");
}

#[tokio::test]
async fn review_enroll_shows_context_card_and_grades_with_fsrs() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Der Hund bellt laut. Die Katze schläft.",
            150,
        )
        .unwrap();
    }
    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form("/lab/review/enroll", "key=hund&text=Hund"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/lab/review?enrolled=1");

    let (status, _h, body) = send(router(t.state.clone()), get("/lab/review?enrolled=1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("What does this word mean?"), "body: {body}");
    assert!(body.contains("Show sentences"), "body: {body}");
    assert!(
        !body.contains("Der Hund bellt laut."),
        "sentences are not shown automatically: {body}"
    );
    assert!(body.contains("data-review-grade"), "body: {body}");

    let (card_id, term_id): (i64, i64) = {
        let conn = t.state.pool.get().unwrap();
        conn.query_row(
            "SELECT c.id, c.term_id FROM review_cards c JOIN terms t ON t.id = c.term_id WHERE t.text_lc = 'hund'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    };
    assert!(term_id > 0);

    let (status, _h, sentences) = send(
        router(t.state.clone()),
        get(&format!("/lab/review/sentences?term_id={term_id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(sentences.contains("Der Hund bellt laut."), "sentences: {sentences}");
    assert!(sentences.contains("Open in book"), "sentences: {sentences}");
    assert!(
        sentences.contains("/texts/1/pages/1?peek=1"),
        "sentence links must open in preview mode: {sentences}"
    );

    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form(
            "/lab/review/grade",
            &format!("card_id={card_id}&rating=3&queue=due&mode=reveal"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = headers["location"].to_str().unwrap();
    assert!(
        location.starts_with("/lab/review?queue=due&mode=reveal&graded=good&days="),
        "location: {location}"
    );
    let (status, _h, body) = send(router(t.state.clone()), get(location)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Nothing due right now"), "body: {body}");
    assert!(body.contains("scheduled again in"), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let logs: i64 = conn
        .query_row("SELECT COUNT(*) FROM review_logs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(logs, 1);
    let reps: i64 = conn
        .query_row(
            "SELECT reps FROM review_cards WHERE id = ?1",
            [card_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(reps, 1);
}

#[tokio::test]
async fn review_shows_sentences_on_demand_and_supports_reveal_choice_and_suspend() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Der Hund bellt laut. Der junge Hund läuft durch den großen Garten.",
            150,
        )
        .unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Hund",
            "dog",
            "Der Hund bellt laut.",
            None,
            Status::Learning,
            &[("gender".to_string(), "masculine".to_string())],
        )
        .unwrap();
        repo.upsert_seed("Katze", "cat", "", None, Status::Known, &[])
            .unwrap();
    }
    let (status, _h, body) = send(router(t.state.clone()), get("/lab/review?enrolled=1")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("What does this word mean?"), "body: {body}");
    assert!(
        body.contains("article-badge article-der"),
        "article shows der with existing color class: {body}"
    );
    assert!(body.contains(">der</span>"), "body: {body}");
    assert!(body.contains("Show sentences"), "body: {body}");
    assert!(body.contains("aria-expanded=\"false\""), "body: {body}");
    assert!(
        body.contains("data-hide-label=\"Hide sentences\""),
        "toggle must carry the hide label: {body}"
    );
    assert!(
        !body.contains(">Hide sentences</a>"),
        "button starts as Show: {body}"
    );
    assert!(
        !body.contains("Der Hund bellt laut."),
        "sentences must not appear automatically: {body}"
    );
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/lab/review?enrolled=1&show_sentences=1"),
    )
    .await;
    assert!(
        body.contains("Der Hund bellt laut."),
        "full-page show_sentences should list sentences: {body}"
    );
    assert!(
        body.contains(">Hide sentences</a>") && body.contains("aria-expanded=\"true\""),
        "expanded state must relabel the button to Hide: {body}"
    );

    let term_id: i64 = {
        let conn = t.state.pool.get().unwrap();
        TermRepo::new(&conn)
            .find_by_lc("hund")
            .unwrap()
            .unwrap()
            .id
    };
    let (status, _h, sentences) = send(
        router(t.state.clone()),
        get(&format!("/lab/review/sentences?term_id={term_id}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(sentences.contains("Der Hund bellt laut."), "sentences: {sentences}");
    assert!(sentences.contains("Open in book"), "sentences: {sentences}");
    assert!(
        sentences.contains("/texts/1/pages/1?peek=1"),
        "sentence links must open in preview mode: {sentences}"
    );

    let (_s, _h, body) = send(router(t.state.clone()), get("/lab/review?mode=choice")).await;
    assert!(body.contains("data-review-choice"), "body: {body}");
    assert!(body.contains("dog"), "body: {body}");
    let (_s, _h, body) = send(router(t.state.clone()), get("/lab/review?mode=cloze")).await;
    assert!(body.contains("What does this word mean?"), "removed mode falls back to reveal: {body}");
    assert!(!body.contains("Der _____"), "cloze mode removed: {body}");
    let (_s, _h, body) = send(router(t.state.clone()), get("/lab/review?mode=typing")).await;
    assert!(!body.contains("data-review-typing"), "typing mode removed: {body}");

    let card_id: i64 = {
        let conn = t.state.pool.get().unwrap();
        conn.query_row("SELECT id FROM review_cards LIMIT 1", [], |row| row.get(0))
            .unwrap()
    };
    let (status, headers, _b) = send(
        router(t.state.clone()),
        post_form(
            "/lab/review/suspend",
            &format!("card_id={card_id}&suspended=1&queue=due&mode=reveal"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(headers["location"]
        .to_str()
        .unwrap()
        .starts_with("/lab/review?queue=due"));
    let (_s, _h, body) = send(router(t.state), get("/lab/review")).await;
    assert!(body.contains("<strong>1</strong> suspended"), "body: {body}");
}

#[tokio::test]
async fn all_learning_tab_lists_words_with_difficulty_and_delete_from_srs() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Der Hund bellt laut. Die Katze schläft.",
            150,
        )
        .unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed(
            "Hund",
            "dog",
            "",
            None,
            Status::Learning,
            &[("gender".to_string(), "masculine".to_string())],
        )
        .unwrap();
        repo.upsert_seed("Katze", "cat", "", None, Status::Learning, &[])
            .unwrap();
    }
    let (status, _h, body) = send(router(t.state.clone()), get("/lab/review?queue=all")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("All Learning words"), "body: {body}");
    assert!(body.contains(">Hund<") || body.contains("Hund</strong>"), "body: {body}");
    assert!(body.contains("Katze"), "body: {body}");
    assert!(body.contains("article-badge article-der"), "body: {body}");
    assert!(body.contains("Difficulty"), "body: {body}");
    assert!(body.contains("Delete from SRS"), "body: {body}");
    assert!(
        !body.contains("What does this word mean?"),
        "All Learning must be a list, not a review card: {body}"
    );
    assert!(!body.contains("data-review-grade"), "body: {body}");

    let (hund_card, katze_card): (i64, i64) = {
        let conn = t.state.pool.get().unwrap();
        (
            conn.query_row(
                "SELECT c.id FROM review_cards c JOIN terms t ON t.id = c.term_id WHERE t.text_lc = 'hund'",
                [],
                |row| row.get(0),
            )
            .unwrap(),
            conn.query_row(
                "SELECT c.id FROM review_cards c JOIN terms t ON t.id = c.term_id WHERE t.text_lc = 'katze'",
                [],
                |row| row.get(0),
            )
            .unwrap(),
        )
    };

    let now = chrono::Utc::now();
    {
        let conn = t.state.pool.get().unwrap();
        wordbytes::services::grade_card(&conn, hund_card, wordbytes::services::ReviewRating::Hard, now)
            .unwrap();
    }
    let difficulty_display: String = {
        let conn = t.state.pool.get().unwrap();
        let value: f64 = conn
            .query_row(
                "SELECT difficulty FROM review_cards WHERE id = ?1",
                [hund_card],
                |row| row.get(0),
            )
            .unwrap();
        format!("{value:.1}")
    };
    let (_s, _h, body) = send(router(t.state.clone()), get("/lab/review?queue=all")).await;
    assert!(body.contains(&difficulty_display), "body: {body}");

    let (status, headers, _b) = send(
        router(t.state.clone()),
        post_form("/lab/review/delete", &format!("card_id={hund_card}")),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/lab/review?queue=all");

    let (_s, _h, body) = send(router(t.state.clone()), get("/lab/review?queue=all")).await;
    assert!(body.contains("Katze"), "body: {body}");
    assert!(!body.contains("Hund</strong>"), "deleted card gone: {body}");
    let _ = katze_card;

    {
        let conn = t.state.pool.get().unwrap();
        let card_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM review_cards c JOIN terms t ON t.id = c.term_id WHERE t.text_lc = 'hund'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(card_count, 0, "sync must not recreate deleted card");
        let status: i32 = conn
            .query_row("SELECT status FROM terms WHERE text_lc = 'hund'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(status, Status::Learning.as_i32());
        let excluded: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM review_exclusions e JOIN terms t ON t.id = e.term_id WHERE t.text_lc = 'hund'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(excluded, 1);
    }

    // Explicitly re-adding from Study List clears the exclusion.
    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/lab/review/enroll", "key=hund&text=Hund"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state), get("/lab/review?queue=all")).await;
    assert!(body.contains("Hund") && body.contains("Katze"), "body: {body}");
}

#[tokio::test]
async fn all_learning_tab_sorts_by_word_meaning_and_difficulty() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "Buch",
            "Der Hund bellt. Die Katze schläft. Der Baum wächst.",
            150,
        )
        .unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Hund", "dog", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Katze", "cat", "", None, Status::Learning, &[])
            .unwrap();
        repo.upsert_seed("Baum", "tree", "", None, Status::Learning, &[])
            .unwrap();
    }
    let pos = |body: &str, word: &str| {
        body.find(&format!("<strong>{word}</strong>"))
            .unwrap_or_else(|| panic!("{word} missing: {body}"))
    };
    let ordered = |body: &str, words: &[&str]| {
        let positions: Vec<usize> = words.iter().map(|word| pos(body, word)).collect();
        positions.windows(2).all(|pair| pair[0] < pair[1])
    };

    // Default: alphabetical by word.
    let (_s, _h, body) = send(router(t.state.clone()), get("/lab/review?queue=all")).await;
    assert!(ordered(&body, &["Baum", "Hund", "Katze"]), "default word asc: {body}");
    assert!(body.contains("▲"), "active word sort shows arrow: {body}");
    assert!(
        body.contains("sort=word&dir=desc"),
        "active column toggles direction: {body}"
    );

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/lab/review?queue=all&sort=word&dir=desc"),
    )
    .await;
    assert!(ordered(&body, &["Katze", "Hund", "Baum"]), "word desc: {body}");
    assert!(body.contains("▼"), "descending arrow: {body}");

    // Meaning: cat (Katze) < dog (Hund) < tree (Baum).
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/lab/review?queue=all&sort=meaning&dir=asc"),
    )
    .await;
    assert!(ordered(&body, &["Katze", "Hund", "Baum"]), "meaning asc: {body}");
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/lab/review?queue=all&sort=meaning&dir=desc"),
    )
    .await;
    assert!(ordered(&body, &["Baum", "Hund", "Katze"]), "meaning desc: {body}");

    // Difficulty: only Hund has one after grading; new cards sort last.
    let hund_card: i64 = {
        let conn = t.state.pool.get().unwrap();
        conn.query_row(
            "SELECT c.id FROM review_cards c JOIN terms t ON t.id = c.term_id WHERE t.text_lc = 'hund'",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    {
        let conn = t.state.pool.get().unwrap();
        wordbytes::services::grade_card(
            &conn,
            hund_card,
            wordbytes::services::ReviewRating::Hard,
            chrono::Utc::now(),
        )
        .unwrap();
    }
    for dir in ["asc", "desc"] {
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&format!("/lab/review?queue=all&sort=difficulty&dir={dir}")),
        )
        .await;
        assert!(
            ordered(&body, &["Hund", "Baum", "Katze"]),
            "difficulty {dir}: graded card first, new cards last by word: {body}"
        );
    }

    // Unknown sort values fall back to word order.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/lab/review?queue=all&sort=bogus&dir=sideways"),
    )
    .await;
    assert!(ordered(&body, &["Baum", "Hund", "Katze"]), "invalid sort falls back: {body}");
}

#[tokio::test]
async fn anki_export_page_and_downloads_tsv_and_csv() {
    let t = test_app_with_lang(Lang::En).await;
    {
        let conn = t.state.pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed(
                "Hund",
                "dog",
                "Der Hund bellt.",
                None,
                Status::Learning,
                &[
                    ("gender".to_string(), "der".to_string()),
                    ("plural".to_string(), "Hunde".to_string()),
                ],
            )
            .unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Katze", "cat", "", None, Status::Known, &[])
            .unwrap();
    }
    let (status, _h, body) = send(router(t.state.clone()), get("/lab/anki-export")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Anki Export"), "body: {body}");
    assert!(
        body.contains("name=\"status_learning\" value=\"true\" checked"),
        "Learning should be checked by default: {body}"
    );
    assert!(
        !body.contains("name=\"status_unknown\" value=\"true\" checked"),
        "body: {body}"
    );
    assert!(
        !body.contains("name=\"status_known\" value=\"true\" checked"),
        "body: {body}"
    );
    assert!(
        !body.contains("name=\"status_ignored\" value=\"true\" checked"),
        "body: {body}"
    );
    assert!(body.contains("Download Anki file"), "body: {body}");

    let (_s, _h, default_download) = send(
        router(t.state.clone()),
        get("/lab/anki-export/download"),
    )
    .await;
    assert!(default_download.contains("Hund"), "Learning included by default");
    assert!(!default_download.contains("Katze"), "Known excluded by default");

    let (status, headers, body) = send(
        router(t.state.clone()),
        get("/lab/anki-export/download?submitted=true&kind=base&status_learning=true&format=tsv"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/tab-separated-values"));
    assert!(
        body.contains("der Hund\tdog · Plural: Hunde\tDer Hund bellt.\twordbytes status-learning")
    );
    assert!(!body.contains("Katze"));
    assert!(headers["content-disposition"]
        .to_str()
        .unwrap()
        .contains("wordbytes-anki.txt"));

    let (status, headers, body) = send(
        router(t.state),
        get("/lab/anki-export/download?submitted=true&kind=base&status_known=true&format=csv"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/csv"));
    assert!(body.contains("Front,Back,Example,Tags"));
    assert!(body.contains("Katze,cat,,wordbytes status-known"));
}
