mod common;

use axum::http::StatusCode;
use common::{get, post_form, seed_terms, seeded_reader_app, send, term_id, test_app};
use wordbytes::models::Status;
use wordbytes::services::import_text;
use wordbytes::web::router;

#[tokio::test]
async fn reader_renders_status_classes_and_term_links() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(body.contains("status-known"));
    assert!(body.contains("Haus"));
    assert!(body.contains("hx-get=\"/terms/"));
    assert!(body.contains("context=reader"));
    assert!(body.contains("class=\"panel-layout\""));
    assert!(body.contains("id=\"term-panel\""));
    let article_end = body.find("</article>").expect("reader text missing");
    let footer = body
        .find("class=\"reader-footer\"")
        .expect("reader footer missing");
    let panel = body.find("id=\"term-panel\"").expect("term panel missing");
    assert!(
        article_end < footer && footer < panel,
        "footer is not directly under the reading text: {body}"
    );
}

#[tokio::test]
async fn turning_hover_meaning_off_removes_only_the_plain_hover_tooltip() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        body.contains("title=\"house\""),
        "default hover tooltip: {body}"
    );
    assert!(
        body.contains("data-hover-compound=\"on\""),
        "compound hover should default on: {body}"
    );

    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/hover-meaning", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);

    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        !body.contains("title=\"house\""),
        "tooltip should be gone: {body}"
    );
    assert!(
        !body.contains("data-hover-compound=\"on\""),
        "compound hover should be off: {body}"
    );
    // The word still links to its panel, and the deliberate quick lookup
    // (hover + modifier key) still shows the meaning.
    assert!(body.contains("Haus"), "body: {body}");
    assert!(
        body.contains("hx-get=\"/terms/"),
        "panel link should stay: {body}"
    );
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("haus", "Haus", "Das Haus ist groß.", 1)),
    )
    .await;
    assert!(body.contains("house"), "quick lookup should stay: {body}");

    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/hover-meaning", "hover_meaning=true"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(
        body.contains("title=\"house\""),
        "tooltip should return: {body}"
    );
    assert!(
        body.contains("data-hover-compound=\"on\""),
        "compound hover should return: {body}"
    );
}

#[tokio::test]
async fn term_panel_shows_meaning_and_all_statuses() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(router(t.state), get(&format!("/terms/{haus}/panel"))).await;
    assert!(body.contains("house"));
    assert!(body.contains("value=\"10\""));
    for label in ["Unbekannt", "Lernend", "Bekannt", "Ignoriert"] {
        assert!(body.contains(label), "fehlender Status: {label}");
    }
    assert!(body.contains("id=\"term-form\""));
    assert!(body.contains("method=\"post\""));
    assert!(body.contains(&format!("action=\"/terms/{haus}\"")));
    assert!(body.contains("class=\"term-parent-form\""));
    assert!(body.contains("name=\"frequency_rank\""));
    assert!(body.contains("id=\"panel-hints\""));
    assert!(body.contains("data-status-remote"));
    assert!(body.contains(&format!("hx-post=\"/terms/{haus}/status\"")));
    assert!(!body.contains("Status wird beim Anklicken sofort gespeichert"));
}

#[tokio::test]
async fn term_panel_shows_the_base_word_frequency_rank() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Häuser", "", None, Status::Unknown)]).await;
    let haus = term_id(&t, "haus").await;
    let haeuser = term_id(&t, "häuser").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1, frequency_rank = 999 WHERE id = ?2",
            [haus, haeuser],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haeuser}/panel?context=reader")),
    )
    .await;
    assert!(
        body.contains("data-frequency-rank=\"10\""),
        "base frequency rank missing: {body}"
    );
    assert!(
        body.contains("term-rank rank-500"),
        "rank band class missing: {body}"
    );
    assert!(
        body.contains("data-base-rank=\"true\""),
        "rank is not marked as the base word's: {body}"
    );
    assert!(
        !body.contains("name=\"frequency_rank\""),
        "reader panel still offers rank editing: {body}"
    );

    // Outside the reader a base word keeps its editable rank field,
    // but a form must not get one either.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel?context=vocabulary")),
    )
    .await;
    assert!(
        body.contains("name=\"frequency_rank\""),
        "base panel lost rank editing: {body}"
    );
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!("/terms/{haeuser}/panel?context=vocabulary")),
    )
    .await;
    assert!(
        body.contains("data-frequency-rank=\"10\""),
        "form panel does not show the base rank: {body}"
    );
    assert!(
        !body.contains("name=\"frequency_rank\""),
        "form panel offers rank editing: {body}"
    );
    assert!(!body.contains("999"), "form's own rank leaked: {body}");
}

#[tokio::test]
async fn reader_panel_marks_likely_names_from_the_book() {
    let t = seeded_reader_app().await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                 (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (1, 'hueber', 'hueber', 'Hueber', 'PROPN', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=hueber&text=Hueber&context=reader&text_id=1"),
    )
    .await;
    assert!(
        body.contains("name-mark term-name-mark"),
        "likely-name diamond missing: {body}"
    );

    // A ranked word in the same book is not a likely name.
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel?context=reader&text_id=1")),
    )
    .await;
    assert!(
        !body.contains("term-name-mark"),
        "ranked word was marked as a likely name: {body}"
    );

    let (_s, _h, page) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(
        page.contains("text_id=1"),
        "reader panel links lost the book context: {page}"
    );
}

#[tokio::test]
async fn likely_names_without_a_row_render_plain_without_creating_one() {
    let t = seeded_reader_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "Namensbuch",
            "Harry sah den Hund. Der Hund lief weg.",
            150,
        )
        .expect("second text importieren");
        conn.execute(
            "INSERT INTO lemma_text_index
                 (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (2, 'harry', 'harry', 'Harry', 'PROPN', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/2/pages/1")).await;
    // The name has no vocabulary row, yet renders plain like a known word…
    assert!(
        body.contains("class=\"word status-known\" data-term-id=\"0\" data-key=\"harry\""),
        "likely name must render plain: {body}"
    );
    // …while an ordinary unknown word on the same page stays blue.
    assert!(
        body.contains("class=\"word status-unknown\" data-term-id=\"0\" data-key=\"hund\""),
        "ordinary unknown must stay blue: {body}"
    );

    // Rendering created no vocabulary row for the name (no Ignored entries
    // just to hide it), and it stays clickable into its panel.
    let conn = t.state.pool.get().unwrap();
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM terms WHERE text_lc = 'harry'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0, "rendering a likely name must not create a term");
    assert!(
        body.contains("data-key=\"harry\""),
        "name must stay clickable: {body}"
    );
}

fn separable_panel_url(key: &str, sentence: &str, index: usize) -> String {
    format!(
        "/terms/panel?key={}&text={}&sentence={}&sentence_index={}&context=reader&text_id=1",
        urlencoding::encode(key),
        urlencoding::encode(key),
        urlencoding::encode(sentence),
        index
    )
}

async fn seed_separable_terms(t: &common::TestApp) {
    seed_terms(
        t,
        &[
            ("aufstehen", "to stand up", None, Status::Unknown),
            ("aussehen", "to look", None, Status::Unknown),
            ("anfangen", "to begin", None, Status::Unknown),
            ("anrufen", "to call", None, Status::Unknown),
        ],
    )
    .await;
    let conn = t.state.pool.get().unwrap();
    for (surface, lemma) in [("stand", "stehen"), ("sieht", "sehen")] {
        conn.execute(
            "INSERT INTO lemma_index
                 (surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (?1, ?2, ?2, 'VERB', 1, '2026-12-08T00:00:00Z')",
            rusqlite::params![surface, lemma],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn separable_verb_banner_resolves_main_clause_from_verb_and_prefix() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;
    let sentence = "Ich stehe um 7 Uhr auf.";

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("stehe", sentence, 1)),
    )
    .await;
    assert!(body.contains("Trennbares Verb:"), "body: {body}");
    assert!(body.contains(">aufstehen</a>"), "body: {body}");
    assert!(body.contains("to stand up"), "body: {body}");

    let (_s, _h, body) = send(
        router(t.state),
        get(&separable_panel_url("auf", sentence, 5)),
    )
    .await;
    assert!(
        body.contains("Trennbares Verb:"),
        "prefix click body: {body}"
    );
    assert!(body.contains(">aufstehen</a>"), "body: {body}");
}

#[tokio::test]
async fn separable_verb_banner_handles_nachfeld_relative_and_coordinated_clauses() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;

    let sentence = "Er sieht heute besser aus als gestern.";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("sieht", sentence, 1)),
    )
    .await;
    assert!(body.contains(">aussehen</a>"), "body: {body}");

    let sentence = "Ich fange jetzt an mit dem Buch.";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("fange", sentence, 1)),
    )
    .await;
    assert!(body.contains(">anfangen</a>"), "body: {body}");

    let sentence = "Ich rufe den Mann, der gestern hier war, heute an.";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("rufe", sentence, 1)),
    )
    .await;
    assert!(body.contains(">anrufen</a>"), "body: {body}");

    let sentence = "Ich stehe auf, und er geht raus.";
    for (key, index) in [("stehe", 1), ("auf", 2)] {
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&separable_panel_url(key, sentence, index)),
        )
        .await;
        assert!(body.contains(">aufstehen</a>"), "body: {body}");
    }
}

#[tokio::test]
async fn separable_verb_banner_rejects_prepositions_and_unverified_verbs() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;

    let sentence = "Das Buch liegt auf dem Tisch.";
    for (key, index) in [("liegt", 2), ("auf", 3)] {
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&separable_panel_url(key, sentence, index)),
        )
        .await;
        assert!(
            !body.contains("Trennbares Verb:"),
            "preposition false positive: {body}"
        );
    }

    let sentence = "Ich bin heute weg.";
    let (_s, _h, body) = send(
        router(t.state),
        get(&separable_panel_url("weg", sentence, 3)),
    )
    .await;
    assert!(
        !body.contains("Trennbares Verb:"),
        "unverified combination was shown: {body}"
    );
}

#[tokio::test]
async fn separable_verb_banner_uses_lemma_for_irregular_past_tense() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;
    let sentence = "Er stand um 7 Uhr auf.";
    let (_s, _h, body) = send(
        router(t.state),
        get(&separable_panel_url("stand", sentence, 1)),
    )
    .await;
    assert!(body.contains("Trennbares Verb:"), "body: {body}");
    assert!(body.contains(">aufstehen</a>"), "body: {body}");
}

#[tokio::test]
async fn imperative_hint_rebuilds_the_base_verb_from_context() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("aufhören", "to stop", None, Status::Unknown),
            ("kämmen", "to comb", None, Status::Unknown),
        ],
    )
    .await;

    // Separable imperative: Hör auf … rebuilds aufhören and links as a form.
    let sentence = "»Hör auf zu fragen.«";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("hör", sentence, 1)),
    )
    .await;
    assert!(body.contains("Mögliches Basiswort:"), "body: {body}");
    assert!(body.contains("aufhören"), "body: {body}");
    assert!(body.contains("to stop"), "body: {body}");
    assert!(
        body.contains("Als Form verknüpfen") || body.contains("Speichern und verknüpfen"),
        "expected link action: {body}"
    );

    // Plain imperative: Kämm dir … rebuilds kämmen.
    let sentence = "»Kämm dir die Haare!«";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("kämm", sentence, 1)),
    )
    .await;
    assert!(body.contains("Mögliches Basiswort:"), "body: {body}");
    assert!(body.contains("kämmen"), "body: {body}");

    // Imperative after clause-initial connectors still counts.
    let sentence = "Und jetzt hör auf zu fragen.";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("hör", sentence, 2)),
    )
    .await;
    assert!(body.contains("aufhören"), "body: {body}");

    // Quick lookup offers the same hint.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&quick_lookup_url(
            "kämm",
            "Kämm",
            "»Kämm dir die Haare!«",
            1,
        )),
    )
    .await;
    assert!(body.contains("Mögliches Basiswort:"), "body: {body}");
    assert!(body.contains("kämmen"), "body: {body}");
}

#[tokio::test]
async fn imperative_hint_stays_silent_for_nouns_and_mid_sentence_words() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Arbeit", "work", None, Status::Unknown),
            ("arbeiten", "to work", None, Status::Unknown),
        ],
    )
    .await;

    // A sentence-initial noun already saved with a meaning gets no guess,
    // even though arbeiten exists in the vocabulary.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url("arbeit", "Arbeit war schwer.", 0)),
    )
    .await;
    assert!(
        !body.contains("Mögliches Basiswort:"),
        "noun false positive: {body}"
    );

    // Mid-sentence, the same shape is not an imperative candidate either:
    // unsaved, so only the position gate can suppress the hint.
    let conn = t.state.pool.get().unwrap();
    conn.execute(
        "DELETE FROM terms WHERE text_lc = 'arbeit'",
        rusqlite::params![],
    )
    .unwrap();
    drop(conn);
    let (_s, _h, body) = send(
        router(t.state),
        get(&separable_panel_url(
            "arbeit",
            "Sie sah die Arbeit heute an.",
            3,
        )),
    )
    .await;
    assert!(
        !body.contains("Mögliches Basiswort:"),
        "mid-sentence false positive: {body}"
    );
}

#[tokio::test]
async fn compound_hint_inherits_the_article_of_its_final_part() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Weltraum", "space", None, Status::Unknown),
            ("Bahnhof", "station", None, Status::Unknown),
        ],
    )
    .await;
    let weltraum = term_id(&t, "weltraum").await;
    let bahnhof = term_id(&t, "bahnhof").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'die')",
            [weltraum],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'der')",
            [bahnhof],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=weltraumbahnhof&text=Weltraumbahnhof"),
    )
    .await;
    assert!(body.contains("Zusammengesetztes Nomen:"), "body: {body}");
    assert!(
        body.contains("article-badge term-article article-der\">der</span> Weltraumbahnhof"),
        "final-part article missing: {body}"
    );
    assert!(
        !body.contains("article-badge term-article article-die"),
        "first-part article was used: {body}"
    );
}

#[tokio::test]
async fn term_panel_lists_extra_attributes() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'das')",
            [haus],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'plural', 'Häuser')",
            [haus],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'pos', 'verb')",
            [haus],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(router(t.state), get(&format!("/terms/{haus}/panel"))).await;
    assert!(body.contains("plural"));
    assert!(body.contains("Häuser"));
    assert!(
        !body.contains(">gender<"),
        "gender is duplicated next to the article badge: {body}"
    );
    assert!(
        !body.contains("<dt>pos</dt>") && !body.contains("<dd>verb</dd>"),
        "pos is duplicated next to the Part of speech dropdown: {body}"
    );
    assert!(
        body.contains("<select name=\"pos\">"),
        "pos dropdown missing: {body}"
    );
    assert!(
        body.contains("article-badge term-article article-das\">das</span>")
            && body.contains(">Haus</button>"),
        "article badge missing or not colored: {body}"
    );
}

#[tokio::test]
async fn term_panel_inherits_the_base_word_article() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Häuser", "", None, Status::Unknown)]).await;
    let haus = term_id(&t, "haus").await;
    let haeuser = term_id(&t, "häuser").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'neuter')",
            [haus],
        )
        .unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1 WHERE id = ?2",
            [haus, haeuser],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(router(t.state), get(&format!("/terms/{haeuser}/panel"))).await;
    assert!(
        body.contains("article-badge term-article article-das\">das</span>")
            && body.contains(">Häuser</button>"),
        "form did not inherit the base article: {body}"
    );
}

#[tokio::test]
async fn term_panel_shows_no_article_without_gender_data() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Baum", "tree", None, Status::Unknown)]).await;
    let baum = term_id(&t, "baum").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'unbekannt')",
            [baum],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(router(t.state), get(&format!("/terms/{baum}/panel"))).await;
    assert!(
        !body.contains("term-article"),
        "word without a recognized gender shows an article: {body}"
    );
    assert!(
        body.contains(">gender<"),
        "unrecognized gender should stay visible: {body}"
    );
}

#[tokio::test]
async fn unknown_zu_infinitive_offers_a_save_and_link_hint() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("anrufen", "to call", None, Status::Unknown)]).await;
    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=anzurufen&text=anzurufen"),
    )
    .await;
    assert!(body.contains("Mögliches Basiswort:"), "body: {body}");
    assert!(body.contains("<strong>anrufen</strong>"), "body: {body}");
    assert!(body.contains("to call"), "body: {body}");
    assert!(body.contains("Speichern"), "body: {body}");
    assert!(body.contains("verknüpfen"), "body: {body}");
    assert!(
        body.contains("name=\"parent\" value=\"anrufen\""),
        "body: {body}"
    );
}

#[tokio::test]
async fn unknown_participle_offers_its_stored_infinitive() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("einkaufen", "to shop", None, Status::Unknown),
            ("halten", "to hold", None, Status::Unknown),
        ],
    )
    .await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=eingekauft&text=eingekauft"),
    )
    .await;
    assert!(body.contains("<strong>einkaufen</strong>"), "body: {body}");

    let (_s, _h, body) = send(router(t.state), get("/terms/panel?key=gehalt&text=Gehalt")).await;
    assert!(
        !body.contains("Mögliches Basiswort:"),
        "capitalized noun was treated as a participle: {body}"
    );
}

#[tokio::test]
async fn compound_hint_lists_stored_parts() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Bahn", "railway", Some(800), Status::Known),
            ("Hof", "yard", Some(1_200), Status::Unknown),
        ],
    )
    .await;
    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=bahnhof&text=Bahnhof"),
    )
    .await;
    assert!(body.contains("Zusammengesetztes Nomen:"), "body: {body}");
    assert!(body.contains(">Bahn</strong>"), "body: {body}");
    assert!(body.contains(">Hof</strong>"), "body: {body}");
    assert!(body.contains("railway"), "body: {body}");
    assert!(
        body.contains("compound-part-dot status-known"),
        "known part dot missing: {body}"
    );
}

#[tokio::test]
async fn compound_hover_hint_returns_compact_parts() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Bahn", "railway", Some(800), Status::Known),
            ("Hof", "yard", Some(1_200), Status::Unknown),
        ],
    )
    .await;
    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/compound-hint?key=bahnhof&text=Bahnhof"),
    )
    .await;
    assert!(body.contains(">Bahn</strong>"), "body: {body}");
    assert!(body.contains(">Hof</strong>"), "body: {body}");
    assert!(body.contains("railway"), "body: {body}");
    assert!(body.contains("compound-part-dot status-known"), "body: {body}");
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "hover hint should stay compact: {body}"
    );
}

#[tokio::test]
async fn compound_hover_hint_is_empty_for_ignored_and_non_candidates() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Bahn", "railway", None, Status::Known),
            ("Hof", "yard", None, Status::Unknown),
            ("Bahnhof", "station", None, Status::Ignored),
        ],
    )
    .await;

    let (status, _h, body) = send(
        router(t.state.clone()),
        get("/terms/compound-hint?key=bahnhof&text=Bahnhof"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "body: {body}");
    assert!(body.is_empty(), "ignored word body: {body}");

    let (status, _h, _) = send(
        router(t.state.clone()),
        get("/terms/compound-hint?key=bahnhof&text=bahnhof"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _h, _) = send(
        router(t.state.clone()),
        get("/terms/compound-hint?key=haus&text=Haus"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _h, _) = send(
        router(t.state),
        get("/terms/compound-hint?key=&text="),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn compound_hint_handles_linking_sounds_and_plurals() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Geburt", "birth", Some(1_500), Status::Unknown),
            ("Tag", "day", Some(200), Status::Unknown),
            ("Haus", "house", Some(300), Status::Unknown),
            ("Bett", "bed", Some(1_100), Status::Unknown),
            ("krank", "sick", Some(1_000), Status::Unknown),
        ],
    )
    .await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=geburtstag&text=Geburtstag"),
    )
    .await;
    assert!(body.contains(">Geburt</strong>"), "body: {body}");
    assert!(body.contains(">Tag</strong>"), "body: {body}");

    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=krankenhausbetten&text=Krankenhausbetten"),
    )
    .await;
    assert!(body.contains(">krank</strong>"), "body: {body}");
    assert!(body.contains(">Haus</strong>"), "body: {body}");
    assert!(body.contains(">Bett</strong>"), "body: {body}");
}

#[tokio::test]
async fn compound_hint_runs_for_all_non_ignored_statuses() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Bahn", "railway", Some(800), Status::Unknown),
            ("Hof", "yard", Some(1_200), Status::Unknown),
            ("Kind", "child", Some(200), Status::Unknown),
            ("Garten", "garden", Some(800), Status::Unknown),
            ("Schule", "school", Some(900), Status::Unknown),
            ("Buch", "book", Some(700), Status::Unknown),
            ("Eis", "ice", Some(9_000), Status::Unknown),
            ("Berg", "mountain", Some(900), Status::Unknown),
            ("Bahnhof", "station", Some(900), Status::Unknown),
            ("Kindergarten", "kindergarten", Some(900), Status::Learning),
            ("Schulbuch", "textbook", Some(900), Status::Known),
            ("Eisberg", "iceberg", Some(900), Status::Ignored),
        ],
    )
    .await;

    for key in ["bahnhof", "kindergarten", "schulbuch"] {
        let word = term_id(&t, key).await;
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&format!("/terms/{word}/panel")),
        )
        .await;
        assert!(
            body.contains("Zusammengesetztes Nomen:"),
            "compound hint missing for {key}: {body}"
        );
    }

    let ignored = term_id(&t, "eisberg").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{ignored}/panel")),
    )
    .await;
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "ignored word still shows a compound hint: {body}"
    );

    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(router(t.state), get(&format!("/terms/{haus}/panel"))).await;
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "short word shows a compound hint: {body}"
    );
}

#[tokio::test]
async fn creating_a_word_with_a_parent_links_the_suggested_base() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("anrufen", "to call", None, Status::Unknown)]).await;
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=anzurufen&key=anzurufen&meaning=&example_sentence=&status=0&parent=anrufen",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Aktuelles Basiswort:"), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let (parent, base_id): (Option<i64>, i64) = conn
        .query_row(
            "SELECT parent_id, (SELECT id FROM terms WHERE text_lc = 'anrufen')
               FROM terms WHERE text_lc = 'anzurufen'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(parent, Some(base_id));
}

#[tokio::test]
async fn saved_form_offers_a_one_click_link_to_its_base() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("anrufen", "to call", None, Status::Unknown),
            ("anzurufen", "", None, Status::Unknown),
        ],
    )
    .await;
    let form_id = term_id(&t, "anzurufen").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{form_id}/panel?context=reader")),
    )
    .await;
    assert!(body.contains("Als Form verknüpfen"), "body: {body}");
    assert!(
        body.contains(&format!("action=\"/terms/{form_id}/parent\"")),
        "body: {body}"
    );

    let (status, _h, body) = send(
        router(t.state),
        post_form(&format!("/terms/{form_id}/parent"), "parent=anrufen"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Aktuelles Basiswort:"), "body: {body}");
}

#[tokio::test]
async fn new_word_panel_offers_an_optional_base_word() {
    let t = seeded_reader_app().await;
    // The create panel (no vocabulary row yet) carries the optional base
    // word field inside its save form.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=jungen&text=Jungen&context=reader"),
    )
    .await;
    assert!(body.contains("Basiswort (optional)"), "body: {body}");
    assert!(body.contains("name=\"parent\""), "body: {body}");

    // An existing word's panel has the separate link form instead.
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!("/terms/{haus}/panel?context=reader")),
    )
    .await;
    assert!(
        !body.contains("Basiswort (optional)"),
        "existing panel must not show the create-only field: {body}"
    );
}

#[tokio::test]
async fn creating_a_word_with_a_base_word_links_and_inherits() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Junge", "boy", Some(500), Status::Known)]).await;
    let base_id = term_id(&t, "junge").await;

    // Save Jungen with Junge as its base word in one step.
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=Jungen&key=jungen&meaning=&example_sentence=Die Jungen trugen Hüte.&frequency_rank=&status=0&parent=Junge&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // The returned panel is the saved form: linked, showing the base.
    assert!(body.contains("Aktuelles Basiswort:"), "body: {body}");
    assert!(body.contains("Junge"), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let (parent_id, status, meaning, example, rank): (
        Option<i64>,
        i64,
        String,
        String,
        Option<i64>,
    ) = conn
        .query_row(
            "SELECT parent_id, status, meaning, example_sentence, frequency_rank
             FROM terms WHERE text_lc = 'jungen'",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(parent_id, Some(base_id), "Jungen must link to Junge");
    assert_eq!(status, 2, "the form inherits the family's Known status");
    assert!(
        meaning.trim().is_empty(),
        "meaning lives on the base only: {meaning}"
    );
    assert!(
        example.trim().is_empty(),
        "example lives on the base only: {example}"
    );
    assert_eq!(rank, None, "forms never store their own rank");
    // The form's example was promoted to the (previously empty) base.
    let base_example: String = conn
        .query_row(
            "SELECT example_sentence FROM terms WHERE id = ?1",
            [base_id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        base_example.contains("Die Jungen trugen Hüte."),
        "base example: {base_example}"
    );
}

#[tokio::test]
async fn creating_a_word_with_a_missing_base_word_creates_it_linked() {
    let t = seeded_reader_app().await;
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=Kinder&key=kinder&meaning=&example_sentence=&frequency_rank=&status=0&parent=Kind&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let conn = t.state.pool.get().unwrap();
    let kind: Option<i64> = conn
        .query_row("SELECT id FROM terms WHERE text_lc = 'kind'", [], |row| {
            row.get(0)
        })
        .ok();
    let kind = kind.expect("missing base word Kind was created");
    let parent_id: Option<i64> = conn
        .query_row(
            "SELECT parent_id FROM terms WHERE text_lc = 'kinder'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(parent_id, Some(kind));
}

#[tokio::test]
async fn updating_a_term_saves_and_emits_htmx_trigger() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (status, headers, body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{haus}"),
            "meaning=house&example_sentence=Das+Haus&frequency_rank=10&status=2",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["status"], "status-known");
    assert_eq!(trigger["termUpdated"]["label"], "Bekannt");
    assert!(body.contains("house"));
    let conn = t.state.pool.get().unwrap();
    let (m, s): (String, i64) = conn
        .query_row(
            "SELECT meaning, status FROM terms WHERE id=?1",
            [haus],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((m.as_str(), s), ("house", 2));
}

#[tokio::test]
async fn updating_a_term_can_rename_the_word() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (status, headers, body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{haus}"),
            "text=Geb%C3%A4ude&meaning=house&example_sentence=Das+Haus&frequency_rank=10&status=2",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["key"], "gebäude");
    assert_eq!(trigger["termUpdated"]["text"], "Gebäude");
    assert!(body.contains("value=\"Gebäude\""), "body: {body}");
    let conn = t.state.pool.get().unwrap();
    let (text, key, meaning): (String, String, String) = conn
        .query_row(
            "SELECT text, text_lc, meaning FROM terms WHERE id=?1",
            [haus],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        (text.as_str(), key.as_str(), meaning.as_str()),
        ("Gebäude", "gebäude", "house")
    );
    assert_eq!(term_id(&t, "gebäude").await, haus);
    let (old_count,): (i64,) = conn
        .query_row("SELECT COUNT(*) FROM terms WHERE text_lc='haus'", [], |r| {
            Ok((r.get(0)?,))
        })
        .unwrap();
    assert_eq!(old_count, 0);
}

#[tokio::test]
async fn renaming_to_an_existing_word_is_rejected() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Baum", "tree", None, Status::Unknown)]).await;
    let baum = term_id(&t, "baum").await;
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{baum}"),
            "text=Haus&meaning=tree&example_sentence=&frequency_rank=&status=0",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("verwendet dieses Wort bereits") || body.contains("already uses"),
        "conflict message missing: {body}"
    );
    let conn = t.state.pool.get().unwrap();
    let text: String = conn
        .query_row("SELECT text FROM terms WHERE id=?1", [baum], |r| r.get(0))
        .unwrap();
    assert_eq!(text, "Baum");
}

#[tokio::test]
async fn adding_meaning_to_unknown_defaults_status_to_learning() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Baum", "", None, Status::Unknown)]).await;
    let baum = term_id(&t, "baum").await;
    let (status, headers, _b) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{baum}"),
            "meaning=tree&example_sentence=&frequency_rank=&status=0",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["status"], "status-learning");
    let conn = t.state.pool.get().unwrap();
    let s: i64 = conn
        .query_row("SELECT status FROM terms WHERE id=?1", [baum], |r| r.get(0))
        .unwrap();
    assert_eq!(s, 1);
}

#[tokio::test]
async fn updating_an_umlaut_term_emits_a_valid_trigger_header() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("grün", "", None, Status::Unknown)]).await;
    let gruen = term_id(&t, "grün").await;
    let (status, headers, _body) = send(
        router(t.state),
        post_form(
            &format!("/terms/{gruen}"),
            "meaning=green&example_sentence=&frequency_rank=&status=0",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["key"], "grün");
}

#[tokio::test]
async fn unknown_word_panel_offers_a_create_form() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state), get("/terms/panel?key=xyz&text=Xyz")).await;
    assert!(body.contains("name=\"text\""));
    assert!(body.contains("name=\"key\""));
    assert!(body.contains("value=\"xyz\""));
    assert!(body.contains("Xyz"));
}

#[tokio::test]
async fn reader_words_expose_the_sentence_for_the_panel() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(
        body.contains("data-sentence=\"Das Haus ist groß.\""),
        "body: {body}"
    );
    assert!(
        body.contains("data-sentence=\"Der Baum ist grün.\""),
        "body: {body}"
    );
    assert!(
        body.contains(
            "data-key=\"haus\" data-sentence=\"Das Haus ist groß.\" data-sentence-index=\"1\""
        ),
        "house sentence index missing: {body}"
    );
    assert!(
        body.contains(
            "data-key=\"baum\" data-sentence=\"Der Baum ist grün.\" data-sentence-index=\"1\""
        ),
        "tree sentence index missing: {body}"
    );
}

#[tokio::test]
async fn new_term_panel_prefills_the_clicked_sentence() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=xyz&text=Xyz&sentence=Das+Haus+ist+gro%C3%9F."),
    )
    .await;
    assert!(
        body.contains(">Das Haus ist groß.</textarea>"),
        "body: {body}"
    );
}

#[tokio::test]
async fn term_panel_shows_google_translate_link_for_the_sentence() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let sentence = "Das Haus ist groß & schön?";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{haus}/panel?context=reader&text_id=1&sentence={}",
            urlencoding::encode(sentence)
        )),
    )
    .await;
    assert!(body.contains("class=\"dict-lookup dict-lookup-compact sentence-translate-link\""), "body: {body}");
    assert!(body.contains("data-sentence-translate"), "body: {body}");
    assert!(
        body.contains("title=\"Satz übersetzen\""),
        "hover tooltip missing: {body}"
    );
    assert!(
        body.contains(
            "href=\"https://translate.google.com/?sl=de&#38;tl=en&#38;text=Das%20Haus%20ist%20gro%C3%9F%20%26%20sch%C3%B6n%3F&#38;op=translate\""
        ),
        "translate URL missing: {body}"
    );
    assert!(
        body.contains("target=\"_blank\" rel=\"noopener noreferrer\""),
        "new-tab safety attrs missing: {body}"
    );

    // No sentence (e.g. opened from Vocabulary) -> no translate icon.
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!("/terms/{haus}/panel?context=vocabulary")),
    )
    .await;
    assert!(!body.contains("sentence-translate-link"), "body: {body}");
}

#[tokio::test]
async fn term_panel_without_meaning_shows_translate_next_to_dictionary_cta() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Baum", "", None, Status::Unknown)]).await;
    let baum = term_id(&t, "baum").await;
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!(
            "/terms/{baum}/panel?context=reader&text_id=1&sentence={}",
            urlencoding::encode("Der Baum ist grün.")
        )),
    )
    .await;
    assert!(body.contains("panel-lookup-cta-row"), "body: {body}");
    assert!(body.contains("sentence-translate-link"), "body: {body}");
    assert!(body.contains("translate.google.com"), "body: {body}");
    assert_eq!(
        body.matches("sentence-translate-link").count(),
        1,
        "translate icon should appear once: {body}"
    );
}

#[tokio::test]
async fn new_term_panel_strips_quotes_from_the_prefilled_sentence() {
    let t = seeded_reader_app().await;
    let sentence = "»Das Haus ist groß.«";
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!(
            "/terms/panel?key=xyz&text=Xyz&sentence={}",
            urlencoding::encode(sentence)
        )),
    )
    .await;
    assert!(
        body.contains(">Das Haus ist groß.</textarea>"),
        "quoted sentence was not cleaned: {body}"
    );
    assert!(
        !body.contains(">»Das Haus ist groß.</textarea>"),
        "opening guillemet remained in the example textarea: {body}"
    );
}

#[tokio::test]
async fn existing_term_panel_strips_quotes_from_a_fallback_sentence() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Baum", "", None, Status::Unknown)]).await;
    let baum = term_id(&t, "baum").await;
    let sentence = "»Der Baum ist grün.«";
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!(
            "/terms/{baum}/panel?sentence={}",
            urlencoding::encode(sentence)
        )),
    )
    .await;
    assert!(
        body.contains(">Der Baum ist grün.</textarea>"),
        "quoted fallback sentence was not cleaned: {body}"
    );
}

#[tokio::test]
async fn existing_term_panel_only_fills_a_missing_example_sentence() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{haus}/panel?sentence=Das+Haus+ist+gro%C3%9F."
        )),
    )
    .await;
    assert!(
        body.contains(">Das Haus ist groß.</textarea>"),
        "body: {body}"
    );

    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE terms SET example_sentence = 'Eigener Satz.' WHERE id = ?1",
            [haus],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!(
            "/terms/{haus}/panel?sentence=Das+Haus+ist+gro%C3%9F."
        )),
    )
    .await;
    assert!(body.contains(">Eigener Satz.</textarea>"), "body: {body}");
    assert!(!body.contains(">Das Haus ist groß.</textarea>"));
}

#[tokio::test]
async fn reader_typography_controls_and_preferences_are_present() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    for expected in [
        "class=\"reader-toolbar\"",
        "data-reader-font-step=\"-5\"",
        "data-reader-font-step=\"5\"",
        "data-reader-font-input",
        "data-reader-leading",
        "data-reader-width",
        "value=\"xwide\"",
        "data-reader-font-family",
        "data-reader-dark",
        "data-reader-focus-toggle",
    ] {
        assert!(body.contains(expected), "missing {expected}: {body}");
    }

    let (_s, _h, js) = send(router(t.state.clone()), get("/static/app.js")).await;
    for expected in [
        "htmx:configRequest",
        "wordbytes.reader.fontPercent",
        "wordbytes.reader.leading",
        "wordbytes.reader.width",
        "wordbytes.reader.fontFamily",
        "wordbytes.reader.focus",
        "wordbytes.theme",
        "data-reader-dark",
        "data-reader-focus-toggle",
    ] {
        assert!(js.contains(expected), "missing {expected}: {js}");
    }

    let (_s, _h, css) = send(router(t.state), get("/static/app.css")).await;
    for expected in [
        "--reader-font-scale",
        "--reader-max-width",
        "--field-bg",
        "data-reader-font=\"literata\"",
        "data-reader-width=\"xwide\"",
        ".reader-text .status-ignored",
        "data-reader-focus=\"on\"",
        "data-theme=\"dark\"",
    ] {
        assert!(css.contains(expected), "missing {expected}: {css}");
    }
}

#[tokio::test]
async fn tts_controls_are_present_in_reader_panel_and_quick_lookup() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;

    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        body.contains("data-read-aloud"),
        "missing read-aloud: {body}"
    );
    assert!(
        body.contains("data-read-aloud-label"),
        "missing read-aloud label: {body}"
    );

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel")),
    )
    .await;
    assert!(
        body.contains("data-pronounce=\"Haus\""),
        "missing panel pronunciation: {body}"
    );

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("haus", "Haus", "Das Haus ist groß.", 1)),
    )
    .await;
    assert!(
        body.contains("data-pronounce=\"Haus\""),
        "missing quick-lookup pronunciation: {body}"
    );

    let (_s, _h, js) = send(router(t.state.clone()), get("/static/app.js")).await;
    for expected in [
        "speechSynthesis",
        "SpeechSynthesisUtterance",
        "\"de-DE\"",
        "data-pronounce",
        "data-read-aloud",
    ] {
        assert!(js.contains(expected), "missing {expected} in app.js");
    }

    let (_s, _h, css) = send(router(t.state), get("/static/app.css")).await;
    assert!(css.contains(".term-pronounce-button"), "missing css: {css}");
    assert!(
        css.contains(".read-aloud-toggle.is-speaking"),
        "missing css: {css}"
    );
}

#[tokio::test]
async fn creating_a_term_stores_it_and_defaults_to_learning() {
    let t = seeded_reader_app().await;
    let (status, headers, body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=Xyz&key=xyz&meaning=thing&example_sentence=&frequency_rank=&status=0",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["status"], "status-learning");
    assert!(body.contains("thing"));
    let conn = t.state.pool.get().unwrap();
    let s: i64 = conn
        .query_row("SELECT status FROM terms WHERE text_lc='xyz'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(s, 1);
}

#[tokio::test]
async fn mark_read_redirects_and_can_set_page_unknowns_known() {
    let t = seeded_reader_app().await;
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/read", "set_unknowns_known=true"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/1");
    let conn = t.state.pool.get().unwrap();
    let read_at: Option<String> = conn
        .query_row(
            "SELECT read_at FROM pages WHERE text_id=1 AND page_number=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(read_at.is_some());
    let baum: i64 = conn
        .query_row("SELECT status FROM terms WHERE text_lc='baum'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(baum, 2);
}

#[tokio::test]
async fn status_endpoint_updates_only_status_and_returns_a_trigger() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (status, headers, body) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{haus}/status"), "status=3"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(body.is_empty());
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["id"], haus);
    assert_eq!(trigger["termUpdated"]["status"], "status-ignored");
    assert_eq!(trigger["panelStatusChanged"]["ignored"], true);
    assert_eq!(trigger["panelStatusChanged"]["wasIgnored"], false);

    let conn = t.state.pool.get().unwrap();
    let (meaning, stored): (String, i64) = conn
        .query_row(
            "SELECT meaning, status FROM terms WHERE id=?1",
            [haus],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(meaning, "house");
    assert_eq!(stored, 3);
}

#[tokio::test]
async fn status_endpoint_emits_a_valid_trigger_for_umlaut_keys() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("grün", "", None, Status::Unknown)]).await;
    let gruen = term_id(&t, "grün").await;
    let (status, headers, _) = send(
        router(t.state),
        post_form(&format!("/terms/{gruen}/status"), "status=2"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let trigger = headers["hx-trigger"].to_str().unwrap();
    let parsed: serde_json::Value = serde_json::from_str(trigger).unwrap();
    assert_eq!(parsed["termUpdated"]["key"], "grün");
}

#[tokio::test]
async fn ignored_terms_show_no_hints() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("anrufen", "to call", None, Status::Unknown),
            ("anzurufen", "", None, Status::Ignored),
            ("aufstehen", "to stand up", None, Status::Unknown),
            ("stehe", "", None, Status::Ignored),
            ("Eis", "ice", None, Status::Unknown),
            ("Berg", "mountain", None, Status::Unknown),
            ("Eisberg", "", None, Status::Ignored),
            ("Hueber", "", None, Status::Ignored),
        ],
    )
    .await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO lemma_text_index
                 (text_id, surface_key, lemma_key, lemma_display, pos, hits, built_at)
             VALUES (1, 'hueber', 'hueber', 'Hueber', 'PROPN', 1, '2026-12-08T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    let anzurufen = term_id(&t, "anzurufen").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{anzurufen}/panel")),
    )
    .await;
    assert!(
        !body.contains("Mögliches Basiswort:"),
        "ignored word still shows a base hint: {body}"
    );

    let eisberg = term_id(&t, "eisberg").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{eisberg}/panel")),
    )
    .await;
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "ignored compound still shows a split: {body}"
    );

    let stehe = term_id(&t, "stehe").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{stehe}/panel?context=reader&text_id=1&sentence={}&sentence_index=1",
            urlencoding::encode("Ich stehe um 7 Uhr auf.")
        )),
    )
    .await;
    assert!(
        !body.contains("Trennbares Verb:"),
        "ignored word still shows a separable verb: {body}"
    );

    let hueber = term_id(&t, "hueber").await;
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!("/terms/{hueber}/panel?context=reader&text_id=1")),
    )
    .await;
    assert!(
        !body.contains("term-name-mark"),
        "ignored likely name still shows a diamond: {body}"
    );
}

#[tokio::test]
async fn panel_delete_removes_the_term() {
    let t = seeded_reader_app().await;
    let haus_id = term_id(&t, "Haus").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{}/panel?context=reader&text_id=1",
            haus_id
        )),
    )
    .await;
    assert!(
        body.contains(&format!("/terms/{}/delete", haus_id)),
        "delete form: {body}"
    );
    assert!(body.contains("term-delete-button"), "delete icon: {body}");

    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{}/delete", haus_id), ""),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty(), "panel clears after delete: {body}");

    let conn = t.state.pool.get().unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM terms WHERE text_lc = 'haus'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    drop(conn);

    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{}/delete", haus_id), ""),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A not-yet-saved word has nothing to delete.
    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=newwort&text=Newwort"),
    )
    .await;
    assert!(
        !body.contains("term-delete-button"),
        "no delete for new words: {body}"
    );
}

#[tokio::test]
async fn quick_status_updates_existing_term_without_panel() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=haus&text=Haus&status=3"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(detail["id"], haus);
    assert_eq!(detail["status"], "status-ignored");
    assert_eq!(detail["label"], "Ignoriert");
    assert_eq!(detail["ignored"], true);
    assert_eq!(detail["was_ignored"], false);

    let conn = t.state.pool.get().unwrap();
    let (meaning, stored): (String, i64) = conn
        .query_row(
            "SELECT meaning, status FROM terms WHERE id=?1",
            [haus],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(meaning, "house");
    assert_eq!(stored, 3);
}

#[tokio::test]
async fn quick_status_creates_missing_word_with_display_form() {
    let t = test_app().await;
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=baum&text=Baum&status=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(detail["id"].as_i64().unwrap() > 0);
    assert_eq!(detail["status"], "status-known");

    let conn = t.state.pool.get().unwrap();
    let (text, key, meaning, stored): (String, String, String, i64) = conn
        .query_row(
            "SELECT text, text_lc, meaning, status FROM terms WHERE text_lc='baum'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(text, "Baum");
    assert_eq!(key, "baum");
    assert_eq!(meaning, "");
    assert_eq!(stored, 2);
}

#[tokio::test]
async fn quick_status_rejects_invalid_input() {
    let t = test_app().await;
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=haus&text=Haus&status=9"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Ungültiger Status"));

    let (status, _h, body) = send(
        router(t.state),
        post_form("/terms/quick-status", "key=&text=&status=2"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("Wort fehlt"));
}

#[tokio::test]
async fn reader_renders_prev_next_links_for_keyboard_shortcuts() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }
    let (_s, _h, first) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(first.contains("id=\"next-page\""));
    assert!(!first.contains("id=\"prev-page\""));
    assert!(first.contains("data-page-jump"));
    assert!(first.contains("data-page-number=\"1\""));
    assert!(first.contains("data-page-count=\"2\""));
    assert!(first.contains("max=\"2\""));
    let (_s, _h, second) = send(router(t.state), get("/texts/1/pages/2")).await;
    assert!(second.contains("id=\"prev-page\""));
    assert!(!second.contains("id=\"next-page\""));
    assert!(second.contains("data-page-number=\"2\""));
}

#[tokio::test]
async fn continuous_mode_is_offered_only_for_normal_multi_page_books() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(body.contains("data-reader-mode-select"), "body: {body}");
    assert!(body.contains("data-reader-stream"), "body: {body}");
    assert!(
        body.contains("data-continuous-available=\"true\""),
        "body: {body}"
    );
    let (_s, _h, peek) = send(router(t.state), get("/texts/1/pages/1?peek=1")).await;
    assert!(
        !peek.contains("data-reader-mode-select"),
        "peek reader must not offer continuous mode: {peek}"
    );
    assert!(
        peek.contains("data-continuous-available=\"false\""),
        "peek reader stream must stay inactive: {peek}"
    );

    let single = seeded_reader_app().await;
    let (_s, _h, one_page) = send(router(single.state), get("/texts/1/pages/1")).await;
    assert!(
        !one_page.contains("data-reader-mode-select"),
        "single-page reader must not offer continuous mode: {one_page}"
    );
    assert!(
        one_page.contains("data-continuous-available=\"false\""),
        "single-page stream must stay inactive: {one_page}"
    );
}

#[tokio::test]
async fn continuous_fragments_are_side_effect_free_until_visited() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }
    // Opening page 1 normally is the active visit.
    let (_s, _h, _body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;

    // Prefetching the next fragment must not move progress or read the page.
    let (status, _h, fragment) =
        send(router(t.state.clone()), get("/texts/1/pages/2/fragment")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(fragment.contains("data-reader-page"), "fragment: {fragment}");
    assert!(fragment.contains("data-page-number=\"2\""), "fragment: {fragment}");
    assert!(!fragment.contains("class=\"reader-toolbar\""), "fragment: {fragment}");
    assert!(!fragment.contains("id=\"term-panel\""), "fragment: {fragment}");
    {
        let conn = t.state.pool.get().unwrap();
        let current: i64 = conn
            .query_row("SELECT current_page FROM texts WHERE id=1", [], |row| row.get(0))
            .unwrap();
        let (read_at, seconds): (Option<String>, i64) = conn
            .query_row(
                "SELECT read_at, seconds_viewed FROM pages WHERE text_id=1 AND page_number=2",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(current, 1, "fragment prefetch changed current_page");
        assert!(read_at.is_none(), "fragment prefetch marked page 2 read");
        assert_eq!(seconds, 0, "fragment prefetch counted reading time");
    }

    // Becoming the active page is what records progress.
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/2/visit", ""),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let conn = t.state.pool.get().unwrap();
    let current: i64 = conn
        .query_row("SELECT current_page FROM texts WHERE id=1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(current, 2);
}

#[tokio::test]
async fn inline_page_read_returns_json_updates_without_redirect() {
    let t = seeded_reader_app().await;
    let mut req = post_form("/texts/1/pages/1/read", "set_unknowns_known=true");
    req.headers_mut()
        .insert("accept", "application/json".parse().unwrap());
    let (status, _headers, body) = send(router(t.state.clone()), req).await;
    assert_eq!(status, StatusCode::OK);
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["next_page"], 1);
    let updates = json["updates"].as_array().unwrap();
    assert!(
        updates
            .iter()
            .any(|update| update["key"] == "baum" && update["status"] == "status-known"),
        "unknown words should be reported as known: {json}"
    );
    let conn = t.state.pool.get().unwrap();
    let read_at: Option<String> = conn
        .query_row(
            "SELECT read_at FROM pages WHERE text_id=1 AND page_number=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(read_at.is_some());
    let baum: i64 = conn
        .query_row("SELECT status FROM terms WHERE text_lc='baum'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(baum, 2);
}

#[tokio::test]
async fn single_page_reader_has_no_page_jump_control() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(
        !body.contains("data-page-jump"),
        "single-page text still renders a jump control: {body}"
    );
}

fn page_read_state(t: &common::TestApp, text_id: i64, page_number: i64) -> (bool, i64) {
    let conn = t.state.pool.get().unwrap();
    conn.query_row(
        "SELECT read_at IS NOT NULL, seconds_viewed FROM pages WHERE text_id = ?1 AND page_number = ?2",
        rusqlite::params![text_id, page_number],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

#[tokio::test]
async fn heartbeat_dwell_accumulates_and_completes_the_page() {
    let t = seeded_reader_app().await;
    // The seed page has 8 words, so the dwell threshold is the 10 s floor.
    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/stats/reading-time", "seconds=5&text_id=1&page=1"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(page_read_state(&t, 1, 1), (false, 5));

    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/stats/reading-time", "seconds=5&text_id=1&page=1"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(page_read_state(&t, 1, 1), (true, 10));
}

#[tokio::test]
async fn forward_navigation_completes_previous_page_only_when_due() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(
            &mut conn,
            "Drei Seiten",
            "Eins zwei. Drei vier. Fünf sechs.",
            2,
        )
        .unwrap();
        // Both early pages have plenty of dwell; jumping 1 -> 3 must
        // complete only the page that was actually left (page 1).
        conn.execute(
            "UPDATE pages SET seconds_viewed = 20 WHERE text_id = 1 AND page_number IN (1, 2)",
            [],
        )
        .unwrap();
    }

    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/1/pages/3")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page_read_state(&t, 1, 1), (true, 20));
    assert_eq!(
        page_read_state(&t, 1, 2),
        (false, 20),
        "skipped page not backfilled"
    );
    assert_eq!(page_read_state(&t, 1, 3), (false, 0));
}

#[tokio::test]
async fn forward_and_backward_navigation_without_dwell_do_not_complete() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }

    // Accidental Next click: no dwell on page 1, so it stays unread.
    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/1/pages/2")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page_read_state(&t, 1, 1), (false, 0));

    // Going backward never completes the page being left.
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE pages SET seconds_viewed = 20 WHERE text_id = 1 AND page_number = 2",
            [],
        )
        .unwrap();
    }
    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page_read_state(&t, 1, 2), (false, 20));
}

#[tokio::test]
async fn paste_text_can_be_edited_page_by_page() {
    let t = seeded_reader_app().await;
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        body.contains("href=\"/texts/1/pages/1/edit\""),
        "edit link missing: {body}"
    );

    let (status, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1/edit")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<textarea name=\"content\""), "body: {body}");
    assert!(body.contains("Baum"), "current content prefilled: {body}");

    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form(
            "/texts/1/pages/1/edit",
            "content=Der+Hund+l%C3%A4uft+schnell.+Die+Katze+schl%C3%A4ft.",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/1");

    let conn = t.state.pool.get().unwrap();
    let (content, word_count): (String, i64) = conn
        .query_row(
            "SELECT content, word_count FROM pages WHERE text_id = 1 AND page_number = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(content.contains("Hund"), "content: {content}");
    assert_eq!(word_count, 7);
    let hund_tokens: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM text_token_counts WHERE text_id = 1 AND key = 'hund'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let baum_tokens: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM text_token_counts WHERE text_id = 1 AND key = 'baum'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(hund_tokens, 1, "token counts refreshed");
    assert_eq!(baum_tokens, 0, "removed word gone from token counts");
    drop(conn);

    let (_s, _h, body) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(body.contains("Hund"), "body: {body}");
    assert!(!body.contains("grün"), "old content gone: {body}");
}

#[tokio::test]
async fn epub_text_cannot_be_edited() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Buch", "Eins zwei. Drei vier.", 150).unwrap();
        conn.execute("UPDATE texts SET source = 'epub' WHERE id = 1", [])
            .unwrap();
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        !body.contains("/texts/1/pages/1/edit"),
        "no edit link for epub: {body}"
    );

    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/1/pages/1/edit")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/edit", "content=Neu+Text."),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let conn = t.state.pool.get().unwrap();
    let content: String = conn
        .query_row(
            "SELECT content FROM pages WHERE text_id = 1 AND page_number = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        content.contains("Eins"),
        "epub content unchanged: {content}"
    );
}

#[tokio::test]
async fn page_edit_rejects_empty_content_and_missing_pages() {
    let t = seeded_reader_app().await;
    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/edit", "content=+++"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/1/pages/99/edit")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _h, _b) = send(router(t.state), get("/texts/99/pages/1/edit")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mark_read_redirects_to_the_next_page() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }
    let (status, headers, _) = send(router(t.state), post_form("/texts/1/pages/1/read", "")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/2");
}

#[tokio::test]
async fn marking_read_resumes_at_the_next_unread_page_and_stops_at_the_last() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/read", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/2");

    let (_s, headers, _) = send(router(t.state.clone()), get("/texts/1")).await;
    assert_eq!(headers["location"], "/texts/1/pages/2");

    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/2/read", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/2");

    let (_s, headers, _) = send(router(t.state), get("/texts/1")).await;
    assert_eq!(headers["location"], "/texts/1/pages/2");
}

#[tokio::test]
async fn text_root_redirects_to_the_current_page() {
    let t = seeded_reader_app().await;
    let (status, headers, _) = send(router(t.state), get("/texts/1")).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers["location"], "/texts/1/pages/1");
}

#[tokio::test]
async fn opening_a_page_records_last_read_and_resumes_there() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zwei Seiten", "Eins zwei. Drei vier.", 2).unwrap();
    }

    let (status, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/2")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Seite 2 / 2"), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let (last_read, current_page): (Option<String>, i64) = conn
        .query_row(
            "SELECT last_read_at, current_page FROM texts WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(last_read.is_some(), "last_read_at was not set");
    assert_eq!(current_page, 2);
    drop(conn);

    let (_s, headers, _) = send(router(t.state.clone()), get("/texts/1")).await;
    assert_eq!(headers["location"], "/texts/1/pages/2");

    let (_s, _h, body) = send(router(t.state), get("/")).await;
    assert!(!body.contains("noch nicht gelesen"), "body: {body}");
    assert!(body.contains("gerade eben"), "body: {body}");
}

#[tokio::test]
async fn missing_page_returns_404() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/texts/1/pages/999")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Fehler 404"), "body: {body}");
    assert!(body.contains("Nicht gefunden"), "body: {body}");
}

#[tokio::test]
async fn vendored_htmx_is_served() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/static/htmx.min.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.len() > 1000, "HTMX-Datei ist leer oder abgeschnitten");
    assert!(body.to_lowercase().contains("htmx"));
}

#[tokio::test]
async fn keyboard_status_saves_and_panel_is_sticky() {
    let t = seeded_reader_app().await;
    let (status, _h, js) = send(router(t.state.clone()), get("/static/app.js")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(js.contains("htmx.trigger(form, \"submit\")"));
    assert!(js.contains("data-confirm-bulk"));
    assert!(js.contains("data-confirm-template"));
    assert!(js.contains("confirmMessage"));
    assert!(js.contains("addEventListener(\"change\""));
    assert!(js.contains("target.form"));
    assert!(js.contains("quick-status"));
    assert!(js.contains("hoveredWord"));
    assert!(js.contains("statusShortcuts"));
    assert!(js.contains("htmx:afterSwap"));

    let (_s, _h, css) = send(router(t.state), get("/static/app.css")).await;
    assert!(css.contains("position: sticky"));
    assert!(css.contains(".panel-layout"));
}

fn quick_lookup_url(key: &str, text: &str, sentence: &str, index: usize) -> String {
    format!(
        "/terms/quick-lookup?key={}&text={}&sentence={}&sentence_index={}&text_id=1",
        urlencoding::encode(key),
        urlencoding::encode(text),
        urlencoding::encode(sentence),
        index
    )
}

#[tokio::test]
async fn quick_lookup_shows_meaning_rank_status_and_panel_link() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("haus", "Haus", "Das Haus ist groß.", 1)),
    )
    .await;
    assert!(body.contains("house"), "body: {body}");
    assert!(body.contains("#10"), "body: {body}");
    assert!(body.contains("Bekannt"), "body: {body}");
    assert!(
        body.contains("data-quick-lookup-key=\"haus\""),
        "body: {body}"
    );
    assert!(
        body.contains(&format!("href=\"/terms/{haus}/panel?context=reader")),
        "body: {body}"
    );
    assert!(body.contains("data-quick-lookup-open"), "body: {body}");
    assert!(!body.contains("Nicht im Vokabular"), "body: {body}");
}

#[tokio::test]
async fn quick_lookup_reports_missing_words_and_splits_compounds() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Bahn", "railway", Some(800), Status::Known),
            ("Hof", "yard", Some(1_200), Status::Unknown),
        ],
    )
    .await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("bahnhof", "Bahnhof", "", 0)),
    )
    .await;
    assert!(body.contains("Nicht im Vokabular"), "body: {body}");
    assert!(body.contains("Zusammengesetztes Nomen:"), "body: {body}");
    assert!(body.contains("railway"), "body: {body}");
    assert!(body.contains("yard"), "body: {body}");
    assert!(body.contains("key=bahnhof"), "body: {body}");
}

#[tokio::test]
async fn quick_lookup_shows_only_verified_separable_verbs() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;

    let sentence = "Er stand um 7 Uhr auf.";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("stand", "stand", sentence, 1)),
    )
    .await;
    assert!(body.contains("Trennbares Verb:"), "body: {body}");
    assert!(body.contains(">aufstehen</a>"), "body: {body}");
    assert!(body.contains("to stand up"), "body: {body}");

    let sentence = "Ich bin heute weg.";
    let (_s, _h, body) = send(
        router(t.state),
        get(&quick_lookup_url("weg", "weg", sentence, 3)),
    )
    .await;
    assert!(
        !body.contains("Trennbares Verb:"),
        "unverified combination was shown: {body}"
    );
}

#[tokio::test]
async fn quick_lookup_keeps_ignored_words_hint_free() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Bahn", "railway", None, Status::Known),
            ("Hof", "yard", None, Status::Unknown),
            ("Bahnhof", "station", None, Status::Ignored),
        ],
    )
    .await;
    let (_s, _h, body) = send(
        router(t.state),
        get(&quick_lookup_url("bahnhof", "Bahnhof", "", 0)),
    )
    .await;
    assert!(body.contains("station"), "body: {body}");
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "ignored word still shows a compound hint: {body}"
    );
}

async fn seed_breit_family(t: &common::TestApp) -> (i64, i64, i64) {
    seed_terms(
        t,
        &[
            ("breit", "broad", Some(904), Status::Unknown),
            ("Breite", "", None, Status::Unknown),
            ("Breiten", "divergent", None, Status::Unknown),
        ],
    )
    .await;
    let breit = term_id(t, "breit").await;
    let breite = term_id(t, "breite").await;
    let breiten = term_id(t, "breiten").await;
    let conn = t.state.pool.get().unwrap();
    conn.execute(
        "UPDATE terms SET example_sentence = 'Base example.' WHERE text_lc = 'breit'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE terms SET parent_id = ?1, example_sentence = 'Form example.' WHERE text_lc = 'breite'",
        [breit],
    )
    .unwrap();
    conn.execute(
        "UPDATE terms SET parent_id = ?1, example_sentence = 'Divergent example.' WHERE text_lc = 'breiten'",
        [breit],
    )
    .unwrap();
    (breit, breite, breiten)
}

#[tokio::test]
async fn form_panel_shows_shared_base_meaning_and_example_with_clickable_base() {
    let t = seeded_reader_app().await;
    let (breit, breite, _breiten) = seed_breit_family(&t).await;

    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{breite}/panel?context=reader&text_id=1")),
    )
    .await;
    assert!(
        body.contains("name=\"meaning\">broad</textarea>"),
        "body: {body}"
    );
    assert!(
        body.contains("name=\"example_sentence\">Base example.</textarea>"),
        "body: {body}"
    );
    assert!(!body.contains("Form example."), "body: {body}");
    assert!(!body.contains("divergent"), "body: {body}");
    assert!(
        body.contains(&format!("/terms/{breit}/panel?context=reader")),
        "body: {body}"
    );
    assert!(body.contains(">breit</strong></a>"), "body: {body}");
}

#[tokio::test]
async fn saving_a_form_updates_the_base_and_clears_all_forms() {
    let t = seeded_reader_app().await;
    let (breit, breite, breiten) = seed_breit_family(&t).await;

    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{breite}"),
            "meaning=wide&example_sentence=New%20example.&status=0&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let conn = t.state.pool.get().unwrap();
    let (base_meaning, base_example): (String, String) = conn
        .query_row(
            "SELECT meaning, example_sentence FROM terms WHERE id = ?1",
            [breit],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(base_meaning, "wide");
    assert_eq!(base_example, "New example.");
    for form_id in [breite, breiten] {
        let (meaning, example): (String, String) = conn
            .query_row(
                "SELECT meaning, example_sentence FROM terms WHERE id = ?1",
                [form_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(meaning, "", "form {form_id} kept its own meaning");
        assert_eq!(example, "", "form {form_id} kept its own example");
    }
    drop(conn);

    let (_s, _h, body) = send(
        router(t.state),
        get(&format!("/terms/{breiten}/panel?context=reader&text_id=1")),
    )
    .await;
    assert!(
        body.contains("name=\"meaning\">wide</textarea>"),
        "body: {body}"
    );
    assert!(
        body.contains("name=\"example_sentence\">New example.</textarea>"),
        "body: {body}"
    );
}

#[tokio::test]
async fn clicked_sentence_fills_the_shared_family_example() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("breit", "broad", Some(904), Status::Unknown),
            ("Breite", "", None, Status::Unknown),
        ],
    )
    .await;
    let breit = term_id(&t, "breit").await;
    let breite = term_id(&t, "breite").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1 WHERE text_lc = 'breite'",
            [breit],
        )
        .unwrap();
    }

    let sentence = "Die Breite ist gross.";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{breite}/panel?context=reader&text_id=1&sentence={}&sentence_index=1",
            urlencoding::encode(sentence)
        )),
    )
    .await;
    assert!(
        body.contains(&format!("name=\"example_sentence\">{sentence}</textarea>")),
        "body: {body}"
    );

    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{breite}"),
            "meaning=broad&example_sentence=Die%20Breite%20ist%20gross.&status=0&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let conn = t.state.pool.get().unwrap();
    let base_example: String = conn
        .query_row(
            "SELECT example_sentence FROM terms WHERE id = ?1",
            [breit],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(base_example, sentence);
}

#[tokio::test]
async fn reader_shows_collapsible_chapter_sidebar_instead_of_dropdown() {
    let t = seeded_reader_app().await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "INSERT INTO chapters (text_id, chapter_number, title, start_page, end_page) VALUES (1, 1, 'Erstes Kapitel', 1, 1)",
            [],
        )
        .unwrap();
    }

    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    // Toolbar toggle + left sidebar replace the old dropdown menu.
    assert!(body.contains("data-chapters-toggle"), "body: {body}");
    assert!(
        body.contains("aria-controls=\"chapter-sidebar\""),
        "body: {body}"
    );
    assert!(body.contains("id=\"chapter-sidebar\""), "body: {body}");
    assert!(body.contains("data-chapter-sidebar"), "body: {body}");
    assert!(body.contains("Erstes Kapitel"), "body: {body}");
    assert!(!body.contains("chapter-menu-trigger"), "body: {body}");
    assert!(!body.contains("chapter-menu-panel"), "body: {body}");
    // The heading above the text stays.
    assert!(body.contains("reader-chapter-heading"), "body: {body}");

    let (_s, _h, js) = send(router(t.state), get("/static/app.js")).await;
    assert!(js.contains("initChapterSidebar"), "app.js: {js}");
    assert!(
        js.contains("wordbytes.reader.chaptersSidebar"),
        "app.js: {js}"
    );
}

fn undo_json_request() -> axum::http::Request<axum::body::Body> {
    let mut req = common::post_form("/undo", "");
    req.headers_mut().insert(
        axum::http::header::ACCEPT,
        axum::http::HeaderValue::from_static("application/json"),
    );
    req
}

#[tokio::test]
async fn undo_json_restores_the_previous_family_status() {
    let t = seeded_reader_app().await;

    // Nothing recorded yet: undone is false, no redirect HTML.
    let (_s, _h, body) = send(router(t.state.clone()), undo_json_request()).await;
    assert!(body.contains("\"undone\":false"), "body: {body}");

    // Change Haus (Known) to Learning via quick status; records history.
    let (_s, _h, _body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=haus&text=Haus&status=1"),
    )
    .await;
    let conn = t.state.pool.get().unwrap();
    let during: i32 = conn
        .query_row("SELECT status FROM terms WHERE text_lc = 'haus'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(during, 1);
    drop(conn);

    // The JSON undo reports the restored term with its old status.
    let (_s, _h, body) = send(router(t.state.clone()), undo_json_request()).await;
    assert!(body.contains("\"undone\":true"), "body: {body}");
    assert!(body.contains("\"key\":\"haus\""), "body: {body}");
    assert!(body.contains("\"status_value\":2"), "body: {body}");
    assert!(body.contains("\"was_ignored\":false"), "body: {body}");

    let conn = t.state.pool.get().unwrap();
    let restored: i32 = conn
        .query_row("SELECT status FROM terms WHERE text_lc = 'haus'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(restored, 2);
    drop(conn);

    // The entry was consumed: a second undo finds nothing.
    let (_s, _h, body) = send(router(t.state), undo_json_request()).await;
    assert!(body.contains("\"undone\":false"), "body: {body}");
}

#[tokio::test]
async fn base_suggestions_returns_matching_base_words_only() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Hausen", "villages", Some(20), Status::Unknown),
            ("Häuser", "", None, Status::Unknown),
        ],
    )
    .await;
    let haus = term_id(&t, "haus").await;
    let haeuser = term_id(&t, "häuser").await;
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1, parent_source = 'manual' WHERE id = ?2",
            [haus, haeuser],
        )
        .unwrap();
    }

    let (status, headers, body) = send(
        router(t.state.clone()),
        get("/terms/base-suggestions?q=HAU"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .contains("application/json"),
        "headers: {headers:?}"
    );
    assert!(body.contains("\"text\":\"Haus\""), "body: {body}");
    assert!(body.contains("\"meaning\":\"house\""), "body: {body}");
    assert!(body.contains("\"text\":\"Hausen\""), "body: {body}");
    let haus_pos = body.find("\"text\":\"Haus\"").unwrap();
    let hausen_pos = body.find("\"text\":\"Hausen\"").unwrap();
    assert!(
        haus_pos < hausen_pos,
        "exact match should come first: {body}"
    );

    // A linked form is not offered as a base word, and the query folds
    // umlauts so plain-letter typing still reaches base words.
    let (_status, _headers, folded) = send(
        router(t.state.clone()),
        get("/terms/base-suggestions?q=h%C3%A4"),
    )
    .await;
    assert!(folded.contains("\"text\":\"Haus\""), "body: {folded}");
    assert!(
        !folded.contains("\"text\":\"Häuser\""),
        "linked form must stay hidden: {folded}"
    );
    let (_status, _headers, forms_only) = send(
        router(t.state.clone()),
        get("/terms/base-suggestions?q=h%C3%A4user"),
    )
    .await;
    assert_eq!(forms_only.trim(), "[]");

    // Short and empty queries do not hit the database.
    let (_status, _headers, short) =
        send(router(t.state.clone()), get("/terms/base-suggestions?q=h")).await;
    assert_eq!(short.trim(), "[]");
    let (_status, _headers, empty) = send(router(t.state), get("/terms/base-suggestions?q=")).await;
    assert_eq!(empty.trim(), "[]");
}

#[tokio::test]
async fn base_suggestions_fold_umlauts_and_limit_to_three() {
    let t = test_app().await;
    seed_terms(
        &t,
        &[
            ("Über", "about", Some(1), Status::Unknown),
            ("Übung", "exercise", Some(2), Status::Unknown),
            ("Übel", "evil", Some(3), Status::Unknown),
            ("Übersicht", "overview", Some(4), Status::Unknown),
            ("Straße", "street", Some(5), Status::Unknown),
        ],
    )
    .await;

    // At most three suggestions are returned.
    let (_status, _headers, body) =
        send(router(t.state.clone()), get("/terms/base-suggestions?q=ub")).await;
    assert_eq!(
        body.matches("\"text\":").count(),
        3,
        "should be capped at three suggestions: {body}"
    );

    // Plain letters and ae/oe/ue digraphs both match umlauts.
    for query in ["uber", "ueber", "ub"] {
        let (_status, _headers, body) = send(
            router(t.state.clone()),
            get(&format!("/terms/base-suggestions?q={query}")),
        )
        .await;
        assert!(
            body.contains("\"text\":\"Über\""),
            "query {query} should match Über: {body}"
        );
    }
    let (_status, _headers, exact) = send(
        router(t.state.clone()),
        get("/terms/base-suggestions?q=uber"),
    )
    .await;
    assert!(
        exact.find("\"text\":\"Über\"") < exact.find("\"text\":\"Übersicht\""),
        "exact folded match should come first: {exact}"
    );

    // ss matches ß.
    let (_status, _headers, strasse) =
        send(router(t.state), get("/terms/base-suggestions?q=strasse")).await;
    assert!(
        strasse.contains("\"text\":\"Straße\""),
        "strasse should match Straße: {strasse}"
    );
}

#[tokio::test]
async fn base_word_inputs_carry_the_suggestion_hook() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;
    let (_s, _h, new_panel) = send(
        router(t.state.clone()),
        get("/terms/panel?key=baum&text=Baum&context=reader"),
    )
    .await;
    assert!(
        new_panel.contains("data-base-suggest"),
        "new-word panel missing autocomplete hook: {new_panel}"
    );
    let (_s, _h, existing_panel) = send(
        router(t.state),
        get(&format!("/terms/{haus}/panel?context=reader")),
    )
    .await;
    assert!(
        existing_panel.contains("data-base-suggest"),
        "existing-word panel missing autocomplete hook: {existing_panel}"
    );
}

#[tokio::test]
async fn term_panel_and_quick_lookup_offer_dictionary_lookup() {
    let t = seeded_reader_app().await;
    let haus = term_id(&t, "haus").await;

    let (_s, _h, panel) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel?context=reader")),
    )
    .await;
    assert!(
        panel.contains("dict-lookup-compact"),
        "known word panel lookup should be compact: {panel}"
    );
    assert!(
        panel.contains("href=\"https://www.dict.cc/?s=Haus\""),
        "panel lookup link missing: {panel}"
    );
    assert_eq!(panel.matches("data-dict-lookup").count(), 1);

    let (_s, _h, new_panel) = send(
        router(t.state.clone()),
        get("/terms/panel?key=xyz&text=Xyz&context=reader"),
    )
    .await;
    assert!(
        new_panel.contains("dict-lookup-prominent"),
        "missing-meaning panel lookup should be prominent: {new_panel}"
    );
    assert!(
        new_panel.contains("href=\"https://www.dict.cc/?s=Xyz\""),
        "new-word panel lookup link missing: {new_panel}"
    );
    assert!(
        new_panel.contains("Im Wörterbuch nachschlagen"),
        "new-word panel lookup label missing: {new_panel}"
    );

    let (_s, _h, quick) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("haus", "Haus", "", 0)),
    )
    .await;
    assert!(quick.contains("dict-lookup-compact"), "{quick}");
    assert!(
        quick.contains("href=\"https://www.dict.cc/?s=Haus\""),
        "{quick}"
    );

    let (_s, _h, missing) =
        send(router(t.state), get(&quick_lookup_url("xyz", "Xyz", "", 0))).await;
    assert!(missing.contains("dict-lookup-prominent"), "{missing}");
    assert!(
        missing.contains("href=\"https://www.dict.cc/?s=Xyz\""),
        "{missing}"
    );
}

#[tokio::test]
async fn unknown_words_in_the_stretch_band_get_the_violet_underline_class() {
    let t = seeded_reader_app().await;
    // One known base word (Haus) with the default multiplier 2 gives a band
    // up to rank 2. Baum (rank 2) is inside, groß (rank 3) is outside.
    seed_terms(
        &t,
        &[
            ("Baum", "", Some(2), Status::Unknown),
            ("groß", "", Some(3), Status::Unknown),
        ],
    )
    .await;
    let span_of = |body: &str, word: &str| {
        let end = body
            .find(&format!(">{word}</span>"))
            .unwrap_or_else(|| panic!("word {word} missing: {body}"));
        let start = body[..end].rfind("<span ").expect("span start");
        body[start..end].to_string()
    };

    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        span_of(&body, "Baum").contains("word-stretch"),
        "in-band word needs stretch class: {body}"
    );
    assert!(
        !span_of(&body, "groß").contains("word-stretch"),
        "out-of-band word must stay dotted: {body}"
    );

    // Raising the band to 3 brings groß in; turning it off removes it again.
    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/stretch-multiplier", "multiplier=3"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        span_of(&body, "groß").contains("word-stretch"),
        "expanded band should include rank 3: {body}"
    );

    // A decimal multiplier works too: 1.5 * 1 known word = rank limit 1.
    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/stretch-multiplier", "multiplier=1.5"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        !body.contains("word-stretch"),
        "rank 2 is outside a 1.5x band with one known word: {body}"
    );

    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/settings/stretch-multiplier", "multiplier=0"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_s, _h, body) = send(router(t.state), get("/texts/1/pages/1")).await;
    assert!(
        !body.contains("word-stretch"),
        "disabled band must not mark any word: {body}"
    );
}

#[tokio::test]
async fn preview_query_variants_do_not_mutate_progress_or_time() {
    let t = seeded_reader_app().await;
    for query in ["?preview=1", "?no_progress=1", "?from=review"] {
        let (status, _h, body) = send(
            router(t.state.clone()),
            get(&format!("/texts/1/pages/1{query}")),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "query {query}: {body}");
        assert!(
            body.contains("reader-peek-banner") && body.contains("data-reader-peek=\"true\""),
            "query {query}: {body}"
        );
        let conn = t.state.pool.get().unwrap();
        let (current_page, last_read): (i64, Option<String>) = conn
            .query_row(
                "SELECT current_page, last_read_at FROM texts WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(current_page, 1, "query {query} changed current page");
        assert!(last_read.is_none(), "query {query} changed last_read_at");
        let (read_at, seconds, bottom): (Option<String>, i64, i64) = conn
            .query_row(
                "SELECT read_at, seconds_viewed, bottom_reached FROM pages WHERE text_id = 1 AND page_number = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert!(read_at.is_none(), "query {query} marked page read");
        assert_eq!(seconds, 0, "query {query} recorded dwell");
        assert_eq!(bottom, 0, "query {query} recorded bottom");
    }
}
