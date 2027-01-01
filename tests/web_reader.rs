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
// Merged: term_panel_shows_meaning_and_all_statuses,
// term_panel_shows_the_base_word_frequency_rank,
// term_panel_lists_extra_attributes,
// term_panel_inherits_the_base_word_article,
// term_panel_shows_no_article_without_gender_data.
async fn term_panel_meaning_rank_article_and_attribute_cases() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("Häuser", "", None, Status::Unknown),
            ("Heft", "notebook", None, Status::Unknown),
            ("Hefte", "", None, Status::Unknown),
            ("Stuhl", "chair", None, Status::Unknown),
        ],
    )
    .await;
    let haus = term_id(&t, "haus").await;
    let haeuser = term_id(&t, "häuser").await;
    let heft = term_id(&t, "heft").await;
    let hefte = term_id(&t, "hefte").await;
    let stuhl = term_id(&t, "stuhl").await;
    {
        let conn = t.state.pool.get().unwrap();
        // Häuser is a form of Haus with its own (ignored) rank.
        conn.execute(
            "UPDATE terms SET parent_id = ?1, frequency_rank = 999 WHERE id = ?2",
            [haus, haeuser],
        )
        .unwrap();
        // Hefte is a form of Heft, whose gender is stored as "neuter".
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'neuter')",
            [heft],
        )
        .unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1 WHERE id = ?2",
            [heft, hefte],
        )
        .unwrap();
        // Stuhl has only an unrecognized gender value.
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'unbekannt')",
            [stuhl],
        )
        .unwrap();
    }

    // Case meaning-and-all-statuses: Haus panel carries meaning, every
    // status, and the save/status wiring.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel")),
    )
    .await;
    for needle in [
        "house",
        "value=\"10\"",
        "id=\"term-form\"",
        "method=\"post\"",
        &format!("action=\"/terms/{haus}\""),
        "class=\"term-parent-form\"",
        "name=\"frequency_rank\"",
        "id=\"panel-hints\"",
        "data-status-remote",
        &format!("hx-post=\"/terms/{haus}/status\""),
    ] {
        assert!(
            body.contains(needle),
            "case meaning-and-all-statuses: missing {needle}: {body}"
        );
    }
    for label in ["Unbekannt", "Lernend", "Bekannt", "Ignoriert"] {
        assert!(
            body.contains(label),
            "case meaning-and-all-statuses: fehlender Status: {label}"
        );
    }
    assert!(
        !body.contains("Status wird beim Anklicken sofort gespeichert"),
        "case meaning-and-all-statuses: {body}"
    );

    // Case extra-attributes: Haus gains gender/plural/pos attributes; the
    // article badge replaces the gender row and pos stays in its dropdown.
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
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel")),
    )
    .await;
    assert!(body.contains("plural"), "case extra-attributes: {body}");
    assert!(body.contains("Häuser"), "case extra-attributes: {body}");
    assert!(
        !body.contains(">gender<"),
        "case extra-attributes: gender is duplicated next to the article badge: {body}"
    );
    assert!(
        !body.contains("<dt>pos</dt>") && !body.contains("<dd>verb</dd>"),
        "case extra-attributes: pos is duplicated next to the Part of speech dropdown: {body}"
    );
    assert!(
        body.contains("<select name=\"pos\">"),
        "case extra-attributes: pos dropdown missing: {body}"
    );
    assert!(
        body.contains("article-badge term-article article-das\">das</span>")
            && body.contains(">Haus"),
        "case extra-attributes: article badge missing or not colored: {body}"
    );

    // Case base-word-frequency-rank: a form shows its base's rank (marked
    // as such) and never an editable rank field; the base keeps editing
    // outside the reader.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haeuser}/panel?context=reader")),
    )
    .await;
    assert!(
        body.contains("data-frequency-rank=\"10\""),
        "case base-word-frequency-rank (reader form): {body}"
    );
    assert!(
        body.contains("term-rank rank-500"),
        "case base-word-frequency-rank (reader form): rank band class missing: {body}"
    );
    assert!(
        body.contains("data-base-rank=\"true\""),
        "case base-word-frequency-rank (reader form): rank is not marked as the base word's: {body}"
    );
    assert!(
        !body.contains("name=\"frequency_rank\""),
        "case base-word-frequency-rank (reader form): reader panel still offers rank editing: {body}"
    );
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel?context=vocabulary")),
    )
    .await;
    assert!(
        body.contains("name=\"frequency_rank\""),
        "case base-word-frequency-rank (vocabulary base): base panel lost rank editing: {body}"
    );
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haeuser}/panel?context=vocabulary")),
    )
    .await;
    assert!(
        body.contains("data-frequency-rank=\"10\""),
        "case base-word-frequency-rank (vocabulary form): form panel does not show the base rank: {body}"
    );
    assert!(
        !body.contains("name=\"frequency_rank\""),
        "case base-word-frequency-rank (vocabulary form): form panel offers rank editing: {body}"
    );
    assert!(
        !body.contains("999"),
        "case base-word-frequency-rank (vocabulary form): form's own rank leaked: {body}"
    );

    // Case inherits-base-article: Hefte inherits Heft's article (stored as
    // "neuter", shown as das).
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{hefte}/panel")),
    )
    .await;
    assert!(
        body.contains("article-badge term-article article-das\">das</span>")
            && body.contains(">Hefte"),
        "case inherits-base-article: form did not inherit the base article: {body}"
    );

    // Case no-article-without-gender-data: Stuhl's unrecognized gender
    // stays visible as a plain attribute, with no article badge.
    let (_s, _h, body) = send(router(t.state), get(&format!("/terms/{stuhl}/panel"))).await;
    assert!(
        !body.contains("term-article"),
        "case no-article-without-gender-data: word without a recognized gender shows an article: {body}"
    );
    assert!(
        body.contains(">gender<"),
        "case no-article-without-gender-data: unrecognized gender should stay visible: {body}"
    );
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
// Merged: separable_verb_banner_resolves_main_clause_from_verb_and_prefix,
// separable_verb_banner_handles_nachfeld_relative_and_coordinated_clauses,
// separable_verb_banner_uses_lemma_for_irregular_past_tense,
// imperative_hint_rebuilds_the_base_verb_from_context,
// unknown_zu_infinitive_offers_a_save_and_link_hint,
// unknown_participle_offers_its_stored_infinitive (positive case).
async fn hint_banners_shown_for_separable_imperative_and_infinitive_cases() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;
    seed_terms(
        &t,
        &[
            ("aufhören", "to stop", None, Status::Unknown),
            ("kämmen", "to comb", None, Status::Unknown),
            ("einkaufen", "to shop", None, Status::Unknown),
            ("halten", "to hold", None, Status::Unknown),
        ],
    )
    .await;
    let cases: &[(&str, &str, &str, usize, &[&str])] = &[
        (
            "main-clause-verb",
            "stehe",
            "Ich stehe um 7 Uhr auf.",
            1,
            &["Trennbares Verb:", ">aufstehen</a>", "to stand up"],
        ),
        (
            "main-clause-prefix",
            "auf",
            "Ich stehe um 7 Uhr auf.",
            5,
            &["Trennbares Verb:", ">aufstehen</a>"],
        ),
        (
            "nachfeld",
            "sieht",
            "Er sieht heute besser aus als gestern.",
            1,
            &[">aussehen</a>"],
        ),
        (
            "mit-nachfeld",
            "fange",
            "Ich fange jetzt an mit dem Buch.",
            1,
            &[">anfangen</a>"],
        ),
        (
            "relative-clause",
            "rufe",
            "Ich rufe den Mann, der gestern hier war, heute an.",
            1,
            &[">anrufen</a>"],
        ),
        (
            "coordinated-verb",
            "stehe",
            "Ich stehe auf, und er geht raus.",
            1,
            &[">aufstehen</a>"],
        ),
        (
            "coordinated-prefix",
            "auf",
            "Ich stehe auf, und er geht raus.",
            2,
            &[">aufstehen</a>"],
        ),
        (
            "irregular-past-lemma",
            "stand",
            "Er stand um 7 Uhr auf.",
            1,
            &["Trennbares Verb:", ">aufstehen</a>"],
        ),
        (
            "imperative-separable",
            "hör",
            "»Hör auf zu fragen.«",
            1,
            &["Mögliches Basiswort:", "aufhören", "to stop"],
        ),
        (
            "imperative-plain",
            "kämm",
            "»Kämm dir die Haare!«",
            1,
            &["Mögliches Basiswort:", "kämmen"],
        ),
        (
            "imperative-after-connector",
            "hör",
            "Und jetzt hör auf zu fragen.",
            2,
            &["aufhören"],
        ),
    ];
    for &(case, key, sentence, index, needles) in cases {
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&separable_panel_url(key, sentence, index)),
        )
        .await;
        for needle in needles {
            assert!(
                body.contains(needle),
                "case {case}: missing {needle}: {body}"
            );
        }
        if case == "imperative-separable" {
            assert!(
                body.contains("Als Form verknüpfen") || body.contains("Speichern und verknüpfen"),
                "case {case}: expected link action: {body}"
            );
        }
    }

    // Quick lookup offers the same imperative hint.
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
    assert!(
        body.contains("Mögliches Basiswort:"),
        "case imperative-quick-lookup: {body}"
    );
    assert!(
        body.contains("kämmen"),
        "case imperative-quick-lookup: {body}"
    );

    // zu-infinitive: anrufen is seeded by seed_separable_terms.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=anzurufen&text=anzurufen"),
    )
    .await;
    for needle in [
        "Mögliches Basiswort:",
        "<strong>anrufen</strong>",
        "to call",
        "Speichern",
        "verknüpfen",
        "name=\"parent\" value=\"anrufen\"",
    ] {
        assert!(
            body.contains(needle),
            "case zu-infinitive: missing {needle}: {body}"
        );
    }

    // Past participle offers its stored infinitive.
    let (_s, _h, body) = send(
        router(t.state),
        get("/terms/panel?key=eingekauft&text=eingekauft"),
    )
    .await;
    assert!(
        body.contains("<strong>einkaufen</strong>"),
        "case participle-positive: {body}"
    );
}

#[tokio::test]
// Merged: separable_verb_banner_rejects_prepositions_and_unverified_verbs,
// imperative_hint_stays_silent_for_nouns_and_mid_sentence_words,
// unknown_participle_offers_its_stored_infinitive (negative case).
async fn hint_banners_stay_silent_for_rejected_cases() {
    let t = seeded_reader_app().await;
    seed_separable_terms(&t).await;
    seed_terms(
        &t,
        &[
            ("Arbeit", "work", None, Status::Unknown),
            ("arbeiten", "to work", None, Status::Unknown),
            ("einkaufen", "to shop", None, Status::Unknown),
            ("halten", "to hold", None, Status::Unknown),
        ],
    )
    .await;

    let cases: &[(&str, &str, &str, usize, &str)] = &[
        (
            "preposition-verb",
            "liegt",
            "Das Buch liegt auf dem Tisch.",
            2,
            "Trennbares Verb:",
        ),
        (
            "preposition-prefix",
            "auf",
            "Das Buch liegt auf dem Tisch.",
            3,
            "Trennbares Verb:",
        ),
        (
            "unverified-weg",
            "weg",
            "Ich bin heute weg.",
            3,
            "Trennbares Verb:",
        ),
        (
            "noun-arbeit",
            "arbeit",
            "Arbeit war schwer.",
            0,
            "Mögliches Basiswort:",
        ),
    ];
    for &(case, key, sentence, index, forbidden) in cases {
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&separable_panel_url(key, sentence, index)),
        )
        .await;
        assert!(
            !body.contains(forbidden),
            "case {case}: unexpected {forbidden}: {body}"
        );
    }

    // Mid-sentence, unsaved: only the position gate can suppress the hint.
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "DELETE FROM terms WHERE text_lc = 'arbeit'",
            rusqlite::params![],
        )
        .unwrap();
    }
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&separable_panel_url(
            "arbeit",
            "Sie sah die Arbeit heute an.",
            3,
        )),
    )
    .await;
    assert!(
        !body.contains("Mögliches Basiswort:"),
        "case mid-sentence-arbeit: {body}"
    );

    // A capitalized noun is not treated as a participle.
    let (_s, _h, body) = send(router(t.state), get("/terms/panel?key=gehalt&text=Gehalt")).await;
    assert!(
        !body.contains("Mögliches Basiswort:"),
        "case capitalized-noun-gehalt: {body}"
    );
}

#[tokio::test]
// Merged: compound_hint_inherits_the_article_of_its_final_part,
// compound_hint_lists_stored_parts, compound_hover_hint_returns_compact_parts,
// compound_hover_hint_is_empty_for_ignored_and_non_candidates,
// compound_hint_handles_linking_sounds_and_plurals,
// compound_hint_runs_for_all_non_ignored_statuses.
async fn compound_hints_parts_articles_statuses_and_hover_cases() {
    let t = seeded_reader_app().await;
    // Haus (known, "house") is seeded by seeded_reader_app and reused as a
    // stored part below; every other word is unique to its case here.
    seed_terms(
        &t,
        &[
            ("Weltraum", "space", None, Status::Unknown),
            ("Bahnhof", "station", None, Status::Unknown),
            ("Bahn", "railway", Some(800), Status::Known),
            ("Hof", "yard", Some(1_200), Status::Unknown),
            ("Geburt", "birth", Some(1_500), Status::Unknown),
            ("Tag", "day", Some(200), Status::Unknown),
            ("Bett", "bed", Some(1_100), Status::Unknown),
            ("krank", "sick", Some(1_000), Status::Unknown),
            ("Kind", "child", Some(200), Status::Unknown),
            ("Garten", "garden", Some(800), Status::Unknown),
            ("Schule", "school", Some(900), Status::Unknown),
            ("Buch", "book", Some(700), Status::Unknown),
            ("Eis", "ice", Some(9_000), Status::Unknown),
            ("Berg", "mountain", Some(900), Status::Unknown),
            ("Kindergarten", "kindergarten", Some(900), Status::Learning),
            ("Schulbuch", "textbook", Some(900), Status::Known),
            ("Eisberg", "iceberg", Some(900), Status::Ignored),
            ("Rat", "council", None, Status::Unknown),
            ("Rathaus", "town hall", None, Status::Ignored),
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

    // Article comes from the final part (Bahnhof = der), not the first.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=weltraumbahnhof&text=Weltraumbahnhof"),
    )
    .await;
    assert!(
        body.contains("Zusammengesetztes Nomen:"),
        "case article-inheritance: {body}"
    );
    assert!(
        body.contains("article-badge term-article article-der\">der</span> Weltraumbahnhof"),
        "case article-inheritance: final-part article missing: {body}"
    );
    assert!(
        !body.contains("article-badge term-article article-die"),
        "case article-inheritance: first-part article was used: {body}"
    );

    // Stored parts in the panel, with the known part dotted.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=bahnhof&text=Bahnhof"),
    )
    .await;
    for needle in [
        "Zusammengesetztes Nomen:",
        ">Bahn</strong>",
        ">Hof</strong>",
        "railway",
        "compound-part-dot status-known",
    ] {
        assert!(
            body.contains(needle),
            "case stored-parts-panel: missing {needle}: {body}"
        );
    }

    // The hover hint returns the same parts, compactly.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/compound-hint?key=bahnhof&text=Bahnhof"),
    )
    .await;
    for needle in [
        ">Bahn</strong>",
        ">Hof</strong>",
        "railway",
        "compound-part-dot status-known",
    ] {
        assert!(
            body.contains(needle),
            "case hover-compact: missing {needle}: {body}"
        );
    }
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "case hover-compact: hover hint should stay compact: {body}"
    );

    // Linking sounds and plurals.
    let linking_cases: &[(&str, &str, &[&str])] = &[
        (
            "linking-geburtstag",
            "/terms/panel?key=geburtstag&text=Geburtstag",
            &[">Geburt</strong>", ">Tag</strong>"],
        ),
        (
            "plural-krankenhausbetten",
            "/terms/panel?key=krankenhausbetten&text=Krankenhausbetten",
            &[">krank</strong>", ">Haus</strong>", ">Bett</strong>"],
        ),
    ];
    for &(case, url, needles) in linking_cases {
        let (_s, _h, body) = send(router(t.state.clone()), get(url)).await;
        for needle in needles {
            assert!(
                body.contains(needle),
                "case {case}: missing {needle}: {body}"
            );
        }
    }

    // The hint runs for every non-ignored status, and only those.
    for (case, key) in [
        ("status-unknown-bahnhof", "bahnhof"),
        ("status-learning-kindergarten", "kindergarten"),
        ("status-known-schulbuch", "schulbuch"),
    ] {
        let word = term_id(&t, key).await;
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&format!("/terms/{word}/panel")),
        )
        .await;
        assert!(
            body.contains("Zusammengesetztes Nomen:"),
            "case {case}: compound hint missing: {body}"
        );
    }
    let eisberg = term_id(&t, "eisberg").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{eisberg}/panel")),
    )
    .await;
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "case status-ignored-eisberg: {body}"
    );
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel")),
    )
    .await;
    assert!(
        !body.contains("Zusammengesetztes Nomen:"),
        "case short-haus-panel: {body}"
    );

    // Hover hint is empty for ignored and non-candidate words.
    let hover_empty: &[(&str, &str, &str, bool)] = &[
        ("hover-ignored-rathaus", "rathaus", "Rathaus", true),
        ("hover-lowercase-bahnhof", "bahnhof", "bahnhof", false),
        ("hover-short-haus", "haus", "Haus", false),
    ];
    for &(case, key, text, expect_empty) in hover_empty {
        let (status, _h, body) = send(
            router(t.state.clone()),
            get(&format!("/terms/compound-hint?key={key}&text={text}")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "case {case}: {body}");
        if expect_empty {
            assert!(body.is_empty(), "case {case}: body: {body}");
        }
    }
    let (status, _h, _body) = send(router(t.state), get("/terms/compound-hint?key=&text=")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "case hover-empty-key");
}

#[tokio::test]
// Merged: creating_a_word_with_a_parent_links_the_suggested_base,
// creating_a_word_with_a_base_word_links_and_inherits,
// creating_a_word_with_a_missing_base_word_creates_it_linked.
async fn creating_words_with_a_base_links_and_inherits_cases() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("anrufen", "to call", None, Status::Unknown),
            ("Junge", "boy", Some(500), Status::Known),
        ],
    )
    .await;
    let junge_id = term_id(&t, "junge").await;

    // Case create-with-suggested-parent: anzurufen links to anrufen.
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=anzurufen&key=anzurufen&meaning=&example_sentence=&status=0&parent=anrufen",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case create-with-suggested-parent");
    assert!(
        body.contains("Aktuelles Basiswort:"),
        "case create-with-suggested-parent: {body}"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let (parent, base_id): (Option<i64>, i64) = conn
            .query_row(
                "SELECT parent_id, (SELECT id FROM terms WHERE text_lc = 'anrufen')
                   FROM terms WHERE text_lc = 'anzurufen'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(parent, Some(base_id), "case create-with-suggested-parent");
    }

    // Case create-with-base-inherits: Jungen links to Junge in one step; the
    // form inherits the family's status and stores no meaning/example/rank.
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=Jungen&key=jungen&meaning=&example_sentence=Die Jungen trugen Hüte.&frequency_rank=&status=0&parent=Junge&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case create-with-base-inherits");
    assert!(
        body.contains("Aktuelles Basiswort:"),
        "case create-with-base-inherits: {body}"
    );
    assert!(
        body.contains("Junge"),
        "case create-with-base-inherits: {body}"
    );
    {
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
        assert_eq!(
            parent_id,
            Some(junge_id),
            "case create-with-base-inherits: Jungen must link to Junge"
        );
        assert_eq!(
            status, 2,
            "case create-with-base-inherits: the form inherits the family's Known status"
        );
        assert!(
            meaning.trim().is_empty(),
            "case create-with-base-inherits: meaning lives on the base only: {meaning}"
        );
        assert!(
            example.trim().is_empty(),
            "case create-with-base-inherits: example lives on the base only: {example}"
        );
        assert_eq!(
            rank, None,
            "case create-with-base-inherits: forms never store their own rank"
        );
        let base_example: String = conn
            .query_row(
                "SELECT example_sentence FROM terms WHERE id = ?1",
                [junge_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            base_example.contains("Die Jungen trugen Hüte."),
            "case create-with-base-inherits: base example: {base_example}"
        );
    }

    // Case create-with-missing-base: Kind is created and Kinder links to it.
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            "/terms",
            "text=Kinder&key=kinder&meaning=&example_sentence=&frequency_rank=&status=0&parent=Kind&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case create-with-missing-base");
    {
        let conn = t.state.pool.get().unwrap();
        let kind: Option<i64> = conn
            .query_row("SELECT id FROM terms WHERE text_lc = 'kind'", [], |row| {
                row.get(0)
            })
            .ok();
        let kind = kind.expect("case create-with-missing-base: missing base word Kind was created");
        let parent_id: Option<i64> = conn
            .query_row(
                "SELECT parent_id FROM terms WHERE text_lc = 'kinder'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(parent_id, Some(kind), "case create-with-missing-base");
    }
}

#[tokio::test]
// Merged: saved_form_offers_a_one_click_link_to_its_base,
// new_word_panel_offers_an_optional_base_word,
// base_word_inputs_carry_the_suggestion_hook.
async fn base_word_link_offers_in_new_and_saved_panels() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("anmelden", "to register", None, Status::Unknown),
            ("anzumelden", "", None, Status::Unknown),
        ],
    )
    .await;

    // Case saved-form-offers-link: an unlinked saved form offers the link,
    // and following it links the form to its base.
    let form_id = term_id(&t, "anzumelden").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{form_id}/panel?context=reader")),
    )
    .await;
    assert!(
        body.contains("Als Form verknüpfen"),
        "case saved-form-offers-link: {body}"
    );
    assert!(
        body.contains(&format!("action=\"/terms/{form_id}/parent\"")),
        "case saved-form-offers-link: {body}"
    );
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{form_id}/parent"), "parent=anmelden"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case saved-form-link-post");
    assert!(
        body.contains("Aktuelles Basiswort:"),
        "case saved-form-link-post: {body}"
    );

    // Case new-panel-optional-base: the create panel (no vocabulary row yet)
    // carries the optional base word field inside its save form, with the
    // autocomplete hook.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get("/terms/panel?key=knaben&text=Knaben&context=reader"),
    )
    .await;
    assert!(
        body.contains("Basiswort (optional)"),
        "case new-panel-optional-base: {body}"
    );
    assert!(
        body.contains("name=\"parent\""),
        "case new-panel-optional-base: {body}"
    );
    assert!(
        body.contains("data-base-suggest"),
        "case new-panel-optional-base: missing autocomplete hook: {body}"
    );

    // Case existing-panel-link-form: an existing word's panel has the
    // separate link form instead of the create-only field, and also carries
    // the autocomplete hook.
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!("/terms/{haus}/panel?context=reader")),
    )
    .await;
    assert!(
        !body.contains("Basiswort (optional)"),
        "case existing-panel-link-form: existing panel must not show the create-only field: {body}"
    );
    assert!(
        body.contains("data-base-suggest"),
        "case existing-panel-link-form: missing autocomplete hook: {body}"
    );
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
// Merged: updating_an_umlaut_term_emits_a_valid_trigger_header,
// status_endpoint_emits_a_valid_trigger_for_umlaut_keys.
async fn umlaut_triggers_are_valid_for_update_and_status_endpoints() {
    let t = seeded_reader_app().await;
    seed_terms(
        &t,
        &[
            ("grün", "", None, Status::Unknown),
            ("schön", "", None, Status::Unknown),
        ],
    )
    .await;

    // Case umlaut-update-term: updating a term with an umlaut key emits a
    // valid JSON htmx trigger.
    let gruen = term_id(&t, "grün").await;
    let (status, headers, _body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{gruen}"),
            "meaning=green&example_sentence=&frequency_rank=&status=0",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case umlaut-update-term");
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(
        trigger["termUpdated"]["key"], "grün",
        "case umlaut-update-term"
    );

    // Case umlaut-status-endpoint: the status endpoint does the same for a
    // different umlaut word.
    let schoen = term_id(&t, "schön").await;
    let (status, headers, _body) = send(
        router(t.state),
        post_form(&format!("/terms/{schoen}/status"), "status=2"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "case umlaut-status-endpoint"
    );
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(
        trigger["termUpdated"]["key"], "schön",
        "case umlaut-status-endpoint"
    );
}

#[tokio::test]
// Merged: reader_words_expose_the_sentence_for_the_panel,
// new_term_panel_prefills_the_clicked_sentence,
// unknown_word_panel_offers_a_create_form,
// new_term_panel_strips_quotes_from_the_prefilled_sentence,
// existing_term_panel_strips_quotes_from_a_fallback_sentence,
// existing_term_panel_only_fills_a_missing_example_sentence,
// clicked_sentence_fills_the_shared_family_example.
async fn clicked_sentence_prefill_cases_for_new_existing_and_family_panels() {
    let t = seeded_reader_app().await;

    // Case reader-words-expose-sentence: reader words carry their sentence
    // and index for the panel.
    let (_s, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    for needle in [
        "data-sentence=\"Das Haus ist groß.\"",
        "data-sentence=\"Der Baum ist grün.\"",
        "data-key=\"haus\" data-sentence=\"Das Haus ist groß.\" data-sentence-index=\"1\"",
        "data-key=\"baum\" data-sentence=\"Der Baum ist grün.\" data-sentence-index=\"1\"",
    ] {
        assert!(
            body.contains(needle),
            "case reader-words-expose-sentence: missing {needle}: {body}"
        );
    }

    // Cases new-panel-*: a new-term panel prefills the clicked sentence
    // (stripped of surrounding quotes when present) inside its create form.
    let new_cases: &[(&str, &str, &str, &str, &str, Option<&str>)] = &[
        (
            "new-panel-plain-prefill",
            "xyz",
            "Xyz",
            "Das Haus ist groß.",
            "Das Haus ist groß.",
            None,
        ),
        (
            "new-panel-strips-quotes",
            "qxz",
            "Qxz",
            "»Der Wolf läuft schnell.«",
            "Der Wolf läuft schnell.",
            Some("»Der Wolf läuft schnell."),
        ),
    ];
    for &(case, key, text, sentence, clean, forbidden) in new_cases {
        let (_s, _h, body) = send(
            router(t.state.clone()),
            get(&format!(
                "/terms/panel?key={key}&text={text}&sentence={}",
                urlencoding::encode(sentence)
            )),
        )
        .await;
        assert!(
            body.contains(&format!(">{clean}</textarea>")),
            "case {case}: prefilled sentence missing: {body}"
        );
        if let Some(forbidden) = forbidden {
            assert!(
                !body.contains(&format!(">{forbidden}</textarea>")),
                "case {case}: opening guillemet remained: {body}"
            );
        }
        // The new-word panel offers a create form carrying key and text.
        for needle in [
            "name=\"text\"",
            "name=\"key\"",
            &format!("value=\"{key}\""),
            text.to_string().as_str(),
        ] {
            assert!(
                body.contains(needle),
                "case {case}: create form missing {needle}: {body}"
            );
        }
    }

    // Case existing-panel-strips-quotes: a saved term without an example
    // gets the cleaned fallback sentence.
    seed_terms(&t, &[("Fuchs", "", None, Status::Unknown)]).await;
    let fuchs = term_id(&t, "fuchs").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{fuchs}/panel?sentence={}",
            urlencoding::encode("»Der Fuchs jagt nachts.«")
        )),
    )
    .await;
    assert!(
        body.contains(">Der Fuchs jagt nachts.</textarea>"),
        "case existing-panel-strips-quotes: {body}"
    );

    // Case existing-panel-only-fills-missing: the clicked sentence fills a
    // missing example, but never overwrites the term's own example.
    let haus = term_id(&t, "haus").await;
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{haus}/panel?sentence={}",
            urlencoding::encode("Das Haus ist groß.")
        )),
    )
    .await;
    assert!(
        body.contains(">Das Haus ist groß.</textarea>"),
        "case existing-panel-only-fills-missing (fills): {body}"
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
        router(t.state.clone()),
        get(&format!(
            "/terms/{haus}/panel?sentence={}",
            urlencoding::encode("Das Haus ist groß.")
        )),
    )
    .await;
    assert!(
        body.contains(">Eigener Satz.</textarea>"),
        "case existing-panel-only-fills-missing (keeps own): {body}"
    );
    assert!(
        !body.contains(">Das Haus ist groß.</textarea>"),
        "case existing-panel-only-fills-missing (keeps own): {body}"
    );

    // Case family-clicked-sentence: a form's clicked sentence fills the
    // shared family example, which saving writes to the base word.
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
        "case family-clicked-sentence: {body}"
    );
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form(
            &format!("/terms/{breite}"),
            "meaning=broad&example_sentence=Die%20Breite%20ist%20gross.&status=0&context=reader",
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case family-clicked-sentence");
    let conn = t.state.pool.get().unwrap();
    let base_example: String = conn
        .query_row(
            "SELECT example_sentence FROM terms WHERE id = ?1",
            [breit],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(base_example, sentence, "case family-clicked-sentence");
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
// Merged: mark_read_redirects_and_can_set_page_unknowns_known,
// inline_page_read_returns_json_updates_without_redirect.
async fn mark_read_form_and_inline_json_set_page_unknowns_known() {
    let t = seeded_reader_app().await;
    // A second, distinct book carries the inline-JSON case so the two
    // mark-read variants stay independent of each other.
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "Zweitbuch", "Die Quokka schläft fest.", 150)
            .expect("second text importieren");
    }
    seed_terms(&t, &[("Quokka", "", None, Status::Unknown)]).await;

    // Case inline-json: an inline page-read returns JSON updates without a
    // redirect and marks the page's unknowns known.
    let mut req = post_form("/texts/2/pages/1/read", "set_unknowns_known=true");
    req.headers_mut()
        .insert("accept", "application/json".parse().unwrap());
    let (status, _headers, body) = send(router(t.state.clone()), req).await;
    assert_eq!(status, StatusCode::OK, "case inline-json");
    let json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(json["ok"], true, "case inline-json: {json}");
    assert_eq!(json["next_page"], 1, "case inline-json: {json}");
    let updates = json["updates"].as_array().unwrap();
    assert!(
        updates
            .iter()
            .any(|update| update["key"] == "quokka" && update["status"] == "status-known"),
        "case inline-json: unknown words should be reported as known: {json}"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let read_at: Option<String> = conn
            .query_row(
                "SELECT read_at FROM pages WHERE text_id=2 AND page_number=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(read_at.is_some(), "case inline-json");
        let quokka: i64 = conn
            .query_row(
                "SELECT status FROM terms WHERE text_lc='quokka'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(quokka, 2, "case inline-json");
    }

    // Case form-redirect: the form variant redirects back to the same
    // (single) page and likewise marks its unknowns known.
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/read", "set_unknowns_known=true"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "case form-redirect");
    assert_eq!(
        headers["location"], "/texts/1/pages/1",
        "case form-redirect"
    );
    let conn = t.state.pool.get().unwrap();
    let read_at: Option<String> = conn
        .query_row(
            "SELECT read_at FROM pages WHERE text_id=1 AND page_number=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(read_at.is_some(), "case form-redirect");
    let baum: i64 = conn
        .query_row("SELECT status FROM terms WHERE text_lc='baum'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(baum, 2, "case form-redirect");
}

#[tokio::test]
// Merged: status_endpoint_updates_only_status_and_returns_a_trigger,
// quick_status_updates_existing_term_without_panel,
// quick_status_creates_missing_word_with_display_form,
// quick_status_rejects_invalid_input.
async fn status_and_quick_status_cases() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Pflaume", "plum", None, Status::Known)]).await;

    // Case status-endpoint: updates only the status and returns a trigger.
    let haus = term_id(&t, "haus").await;
    let (status, headers, body) = send(
        router(t.state.clone()),
        post_form(&format!("/terms/{haus}/status"), "status=3"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "case status-endpoint");
    assert!(body.is_empty(), "case status-endpoint: {body}");
    let trigger: serde_json::Value =
        serde_json::from_str(headers["hx-trigger"].to_str().unwrap()).unwrap();
    assert_eq!(trigger["termUpdated"]["id"], haus, "case status-endpoint");
    assert_eq!(
        trigger["termUpdated"]["status"], "status-ignored",
        "case status-endpoint"
    );
    assert_eq!(
        trigger["panelStatusChanged"]["ignored"], true,
        "case status-endpoint"
    );
    assert_eq!(
        trigger["panelStatusChanged"]["wasIgnored"], false,
        "case status-endpoint"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let (meaning, stored): (String, i64) = conn
            .query_row(
                "SELECT meaning, status FROM terms WHERE id=?1",
                [haus],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(meaning, "house", "case status-endpoint");
        assert_eq!(stored, 3, "case status-endpoint");
    }

    // Case quick-status-updates: an existing word is updated without a panel.
    let pflaume = term_id(&t, "pflaume").await;
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=pflaume&text=Pflaume&status=3"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case quick-status-updates");
    let detail: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(detail["id"], pflaume, "case quick-status-updates");
    assert_eq!(
        detail["status"], "status-ignored",
        "case quick-status-updates"
    );
    assert_eq!(detail["label"], "Ignoriert", "case quick-status-updates");
    assert_eq!(detail["ignored"], true, "case quick-status-updates");
    assert_eq!(detail["was_ignored"], false, "case quick-status-updates");
    {
        let conn = t.state.pool.get().unwrap();
        let (meaning, stored): (String, i64) = conn
            .query_row(
                "SELECT meaning, status FROM terms WHERE id=?1",
                [pflaume],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(meaning, "plum", "case quick-status-updates");
        assert_eq!(stored, 3, "case quick-status-updates");
    }

    // Case quick-status-creates: a missing word is created with its
    // display form.
    let (status, _h, body) = send(
        router(t.state.clone()),
        post_form("/terms/quick-status", "key=quitte&text=Quitte&status=2"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "case quick-status-creates");
    let detail: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert!(
        detail["id"].as_i64().unwrap() > 0,
        "case quick-status-creates"
    );
    assert_eq!(
        detail["status"], "status-known",
        "case quick-status-creates"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let (text, key, meaning, stored): (String, String, String, i64) = conn
            .query_row(
                "SELECT text, text_lc, meaning, status FROM terms WHERE text_lc='quitte'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(text, "Quitte", "case quick-status-creates");
        assert_eq!(key, "quitte", "case quick-status-creates");
        assert_eq!(meaning, "", "case quick-status-creates");
        assert_eq!(stored, 2, "case quick-status-creates");
    }

    // Cases quick-status-invalid-*: invalid input is rejected.
    let invalid_cases: &[(&str, &str, &str)] = &[
        (
            "quick-status-invalid-status",
            "key=haus&text=Haus&status=9",
            "Ungültiger Status",
        ),
        (
            "quick-status-missing-word",
            "key=&text=&status=2",
            "Wort fehlt",
        ),
    ];
    for &(case, form, message) in invalid_cases {
        let (status, _h, body) = send(
            router(t.state.clone()),
            post_form("/terms/quick-status", form),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "case {case}: {body}");
        assert!(body.contains(message), "case {case}: {body}");
    }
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
// Merged: reader_renders_prev_next_links_for_keyboard_shortcuts,
// continuous_mode_is_offered_only_for_normal_multi_page_books,
// continuous_fragments_are_side_effect_free_until_visited,
// single_page_reader_has_no_page_jump_control.
async fn continuous_mode_prev_next_and_fragment_journey() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "ContinuousBuch", "Alpha Beta. Gamma Delta.", 2).unwrap();
        import_text(&mut conn, "FragmentBuch", "Rot Tisch. Blau Stuhl.", 2).unwrap();
        import_text(&mut conn, "SingleBuch", "Nur eine Seite hier.", 150).unwrap();
    }

    // Case prev-next-first-page: keyboard prev/next links and page jump on
    // page 1 of a multi-page book, which also offers continuous mode.
    let (_s, _h, first) = send(router(t.state.clone()), get("/texts/1/pages/1")).await;
    assert!(
        first.contains("id=\"next-page\""),
        "case prev-next-first-page: {first}"
    );
    assert!(
        !first.contains("id=\"prev-page\""),
        "case prev-next-first-page: {first}"
    );
    assert!(
        first.contains("data-page-jump"),
        "case prev-next-first-page: {first}"
    );
    assert!(
        first.contains("data-page-number=\"1\""),
        "case prev-next-first-page: {first}"
    );
    assert!(
        first.contains("data-page-count=\"2\""),
        "case prev-next-first-page: {first}"
    );
    assert!(
        first.contains("max=\"2\""),
        "case prev-next-first-page: {first}"
    );
    assert!(
        first.contains("data-reader-mode-select"),
        "case continuous-offered-multi-page: {first}"
    );
    assert!(
        first.contains("data-reader-stream"),
        "case continuous-offered-multi-page: {first}"
    );
    assert!(
        first.contains("data-continuous-available=\"true\""),
        "case continuous-offered-multi-page: {first}"
    );

    // Case prev-next-second-page.
    let (_s, _h, second) = send(router(t.state.clone()), get("/texts/1/pages/2")).await;
    assert!(
        second.contains("id=\"prev-page\""),
        "case prev-next-second-page: {second}"
    );
    assert!(
        !second.contains("id=\"next-page\""),
        "case prev-next-second-page: {second}"
    );
    assert!(
        second.contains("data-page-number=\"2\""),
        "case prev-next-second-page: {second}"
    );

    // Case continuous-peek-not-offered: a peek reader must not offer it.
    let (_s, _h, peek) = send(router(t.state.clone()), get("/texts/1/pages/1?peek=1")).await;
    assert!(
        !peek.contains("data-reader-mode-select"),
        "case continuous-peek-not-offered: peek reader must not offer continuous mode: {peek}"
    );
    assert!(
        peek.contains("data-continuous-available=\"false\""),
        "case continuous-peek-not-offered: peek reader stream must stay inactive: {peek}"
    );

    // Case fragment-side-effect-free: prefetching the next fragment of the
    // second book must not move progress or read the page; becoming the
    // active page (visit) is what records progress.
    let (_s, _h, _body) = send(router(t.state.clone()), get("/texts/2/pages/1")).await;
    let (status, _h, fragment) =
        send(router(t.state.clone()), get("/texts/2/pages/2/fragment")).await;
    assert_eq!(status, StatusCode::OK, "case fragment-side-effect-free");
    assert!(
        fragment.contains("data-reader-page"),
        "case fragment-side-effect-free: {fragment}"
    );
    assert!(
        fragment.contains("data-page-number=\"2\""),
        "case fragment-side-effect-free: {fragment}"
    );
    assert!(
        !fragment.contains("class=\"reader-toolbar\""),
        "case fragment-side-effect-free: {fragment}"
    );
    assert!(
        !fragment.contains("id=\"term-panel\""),
        "case fragment-side-effect-free: {fragment}"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let current: i64 = conn
            .query_row("SELECT current_page FROM texts WHERE id=2", [], |row| {
                row.get(0)
            })
            .unwrap();
        let (read_at, seconds): (Option<String>, i64) = conn
            .query_row(
                "SELECT read_at, seconds_viewed FROM pages WHERE text_id=2 AND page_number=2",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            current, 1,
            "case fragment-side-effect-free: fragment prefetch changed current_page"
        );
        assert!(
            read_at.is_none(),
            "case fragment-side-effect-free: fragment prefetch marked page 2 read"
        );
        assert_eq!(
            seconds, 0,
            "case fragment-side-effect-free: fragment prefetch counted reading time"
        );
    }
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form("/texts/2/pages/2/visit", ""),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "case fragment-visit-records-progress"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let current: i64 = conn
            .query_row("SELECT current_page FROM texts WHERE id=2", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(current, 2, "case fragment-visit-records-progress");
    }

    // Cases single-page-no-jump / single-page-no-continuous: a single-page
    // book gets neither control.
    let (_s, _h, one_page) = send(router(t.state), get("/texts/3/pages/1")).await;
    assert!(
        !one_page.contains("data-page-jump"),
        "case single-page-no-jump: single-page text still renders a jump control: {one_page}"
    );
    assert!(
        !one_page.contains("data-reader-mode-select"),
        "case single-page-no-continuous: single-page reader must not offer continuous mode: {one_page}"
    );
    assert!(
        one_page.contains("data-continuous-available=\"false\""),
        "case single-page-no-continuous: single-page stream must stay inactive: {one_page}"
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
// Merged: heartbeat_dwell_accumulates_and_completes_the_page,
// forward_navigation_completes_previous_page_only_when_due,
// forward_and_backward_navigation_without_dwell_do_not_complete.
async fn navigation_dwell_journey_completes_only_due_pages() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "DwellBuch", "Herd Ofen. Lampe Tisch.", 150).unwrap();
        import_text(
            &mut conn,
            "ForwardBuch",
            "Rot Fisch. Grün Vogel. Blau Berg.",
            2,
        )
        .unwrap();
        import_text(&mut conn, "NoDwellBuch", "Sonne Mond. Stern Wolke.", 2).unwrap();
        // Both early pages of the forward book have plenty of dwell.
        conn.execute(
            "UPDATE pages SET seconds_viewed = 20 WHERE text_id = 2 AND page_number IN (1, 2)",
            [],
        )
        .unwrap();
    }

    // Cases heartbeat-*: dwell accumulates in chunks and completes the
    // page at the threshold. The short first page keeps the 10 s floor.
    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/stats/reading-time", "seconds=5&text_id=1&page=1"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "case heartbeat-first-chunk");
    assert_eq!(
        page_read_state(&t, 1, 1),
        (false, 5),
        "case heartbeat-first-chunk"
    );
    let (status, _h, _b) = send(
        router(t.state.clone()),
        post_form("/stats/reading-time", "seconds=5&text_id=1&page=1"),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "case heartbeat-completes-page"
    );
    assert_eq!(
        page_read_state(&t, 1, 1),
        (true, 10),
        "case heartbeat-completes-page"
    );

    // Cases forward-due-*: jumping 1 -> 3 completes only the page that was
    // actually left (page 1); the skipped page is not backfilled.
    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/2/pages/3")).await;
    assert_eq!(status, StatusCode::OK, "case forward-due");
    assert_eq!(
        page_read_state(&t, 2, 1),
        (true, 20),
        "case forward-due-completes-left-page"
    );
    assert_eq!(
        page_read_state(&t, 2, 2),
        (false, 20),
        "case forward-due-skips-page-2: skipped page not backfilled"
    );
    assert_eq!(
        page_read_state(&t, 2, 3),
        (false, 0),
        "case forward-due-arrival-page"
    );

    // Case forward-no-dwell: an accidental Next click with no dwell on
    // page 1 leaves it unread.
    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/3/pages/2")).await;
    assert_eq!(status, StatusCode::OK, "case forward-no-dwell");
    assert_eq!(
        page_read_state(&t, 3, 1),
        (false, 0),
        "case forward-no-dwell"
    );

    // Case backward-never-completes: going backward never completes the
    // page being left, however much dwell it has.
    {
        let conn = t.state.pool.get().unwrap();
        conn.execute(
            "UPDATE pages SET seconds_viewed = 20 WHERE text_id = 3 AND page_number = 2",
            [],
        )
        .unwrap();
    }
    let (status, _h, _b) = send(router(t.state.clone()), get("/texts/3/pages/1")).await;
    assert_eq!(status, StatusCode::OK, "case backward-never-completes");
    assert_eq!(
        page_read_state(&t, 3, 2),
        (false, 20),
        "case backward-never-completes"
    );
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
// Merged: opening_a_page_records_last_read_and_resumes_there,
// text_root_redirects_to_the_current_page,
// mark_read_redirects_to_the_next_page,
// marking_read_resumes_at_the_next_unread_page_and_stops_at_the_last.
async fn reading_journey_opening_progress_and_mark_read_resume() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        import_text(&mut conn, "JourneyBuch", "Apfel Birne. Pfirsich Traube.", 2).unwrap();
    }

    // Case opening-records-progress: opening page 2 records last-read and
    // the current page.
    let (status, _h, body) = send(router(t.state.clone()), get("/texts/1/pages/2")).await;
    assert_eq!(status, StatusCode::OK, "case opening-records-progress");
    assert!(
        body.contains("Seite 2 / 2"),
        "case opening-records-progress: {body}"
    );
    {
        let conn = t.state.pool.get().unwrap();
        let (last_read, current_page): (Option<String>, i64) = conn
            .query_row(
                "SELECT last_read_at, current_page FROM texts WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert!(
            last_read.is_some(),
            "case opening-records-progress: last_read_at was not set"
        );
        assert_eq!(current_page, 2, "case opening-records-progress");
    }

    // Case text-root-redirects-to-current: the text root resumes at the
    // current page.
    let (_s, headers, _) = send(router(t.state.clone()), get("/texts/1")).await;
    assert_eq!(
        headers["location"], "/texts/1/pages/2",
        "case text-root-redirects-to-current"
    );

    // Case home-shows-recently-read: the library home no longer calls the
    // book unread.
    let (_s, _h, body) = send(router(t.state.clone()), get("/")).await;
    assert!(
        !body.contains("noch nicht gelesen"),
        "case home-shows-recently-read: {body}"
    );
    assert!(
        body.contains("gerade eben"),
        "case home-shows-recently-read: {body}"
    );

    // Case mark-read-redirects-to-next-page.
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/1/read", ""),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::SEE_OTHER,
        "case mark-read-redirects-to-next-page"
    );
    assert_eq!(
        headers["location"], "/texts/1/pages/2",
        "case mark-read-redirects-to-next-page"
    );

    // Case resume-at-next-unread.
    let (_s, headers, _) = send(router(t.state.clone()), get("/texts/1")).await;
    assert_eq!(
        headers["location"], "/texts/1/pages/2",
        "case resume-at-next-unread"
    );

    // Cases mark-last-and-resume-stops-at-last: marking the last page
    // stays there, and the text root keeps resuming there.
    let (status, headers, _) = send(
        router(t.state.clone()),
        post_form("/texts/1/pages/2/read", ""),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER, "case mark-last-page");
    assert_eq!(
        headers["location"], "/texts/1/pages/2",
        "case mark-last-page"
    );
    let (_s, headers, _) = send(router(t.state), get("/texts/1")).await;
    assert_eq!(
        headers["location"], "/texts/1/pages/2",
        "case resume-stops-at-last"
    );
}

#[tokio::test]
async fn missing_page_returns_404() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/texts/1/pages/999")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("Fehler 404"), "body: {body}");
    assert!(body.contains("Nicht gefunden"), "body: {body}");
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
// Merged: term_panel_and_quick_lookup_offer_dictionary_lookup,
// term_panel_shows_google_translate_link_for_the_sentence,
// term_panel_without_meaning_shows_translate_next_to_dictionary_cta.
async fn term_panel_dictionary_and_sentence_translate_link_cases() {
    let t = seeded_reader_app().await;
    seed_terms(&t, &[("Birne", "", None, Status::Unknown)]).await;
    let haus = term_id(&t, "haus").await;
    let birne = term_id(&t, "birne").await;

    // Case dict-known-panel: a known word's panel lookup is compact.
    let (_s, _h, panel) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel?context=reader")),
    )
    .await;
    assert!(
        panel.contains("dict-lookup-compact"),
        "case dict-known-panel: {panel}"
    );
    assert!(
        panel.contains("href=\"https://www.dict.cc/?s=Haus\""),
        "case dict-known-panel: panel lookup link missing: {panel}"
    );
    assert_eq!(
        panel.matches("data-dict-lookup").count(),
        1,
        "case dict-known-panel"
    );

    // Case dict-new-panel: a missing-meaning panel lookup is prominent.
    let (_s, _h, new_panel) = send(
        router(t.state.clone()),
        get("/terms/panel?key=xyz&text=Xyz&context=reader"),
    )
    .await;
    assert!(
        new_panel.contains("dict-lookup-prominent"),
        "case dict-new-panel: {new_panel}"
    );
    assert!(
        new_panel.contains("href=\"https://www.dict.cc/?s=Xyz\""),
        "case dict-new-panel: new-word panel lookup link missing: {new_panel}"
    );
    assert!(
        new_panel.contains("Im Wörterbuch nachschlagen"),
        "case dict-new-panel: new-word panel lookup label missing: {new_panel}"
    );

    // Case dict-quick-known / dict-quick-missing: quick lookup mirrors the
    // panel variants.
    let (_s, _h, quick) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("haus", "Haus", "", 0)),
    )
    .await;
    assert!(
        quick.contains("dict-lookup-compact"),
        "case dict-quick-known: {quick}"
    );
    assert!(
        quick.contains("href=\"https://www.dict.cc/?s=Haus\""),
        "case dict-quick-known: {quick}"
    );
    let (_s, _h, missing) = send(
        router(t.state.clone()),
        get(&quick_lookup_url("xyz", "Xyz", "", 0)),
    )
    .await;
    assert!(
        missing.contains("dict-lookup-prominent"),
        "case dict-quick-missing: {missing}"
    );
    assert!(
        missing.contains("href=\"https://www.dict.cc/?s=Xyz\""),
        "case dict-quick-missing: {missing}"
    );

    // Case translate-link-with-sentence: the clicked sentence gets a
    // Google Translate link in a new tab.
    let sentence = "Das Haus ist groß & schön?";
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!(
            "/terms/{haus}/panel?context=reader&text_id=1&sentence={}",
            urlencoding::encode(sentence)
        )),
    )
    .await;
    assert!(
        body.contains("class=\"dict-lookup dict-lookup-compact sentence-translate-link\""),
        "case translate-link-with-sentence: {body}"
    );
    assert!(
        body.contains("data-sentence-translate"),
        "case translate-link-with-sentence: {body}"
    );
    assert!(
        body.contains("title=\"Satz übersetzen\""),
        "case translate-link-with-sentence: hover tooltip missing: {body}"
    );
    assert!(
        body.contains(
            "href=\"https://translate.google.com/?sl=de&#38;tl=en&#38;text=Das%20Haus%20ist%20gro%C3%9F%20%26%20sch%C3%B6n%3F&#38;op=translate\""
        ),
        "case translate-link-with-sentence: translate URL missing: {body}"
    );
    assert!(
        body.contains("target=\"_blank\" rel=\"noopener noreferrer\""),
        "case translate-link-with-sentence: new-tab safety attrs missing: {body}"
    );

    // Case translate-absent-without-sentence: no sentence (e.g. opened from
    // Vocabulary) -> no translate icon.
    let (_s, _h, body) = send(
        router(t.state.clone()),
        get(&format!("/terms/{haus}/panel?context=vocabulary")),
    )
    .await;
    assert!(
        !body.contains("sentence-translate-link"),
        "case translate-absent-without-sentence: {body}"
    );

    // Case translate-without-meaning: a word without a meaning shows the
    // translate icon once, next to the dictionary CTA row.
    let (_s, _h, body) = send(
        router(t.state),
        get(&format!(
            "/terms/{birne}/panel?context=reader&text_id=1&sentence={}",
            urlencoding::encode("Die Birne ist reif.")
        )),
    )
    .await;
    assert!(
        body.contains("panel-lookup-cta-row"),
        "case translate-without-meaning: {body}"
    );
    assert!(
        body.contains("sentence-translate-link"),
        "case translate-without-meaning: {body}"
    );
    assert!(
        body.contains("translate.google.com"),
        "case translate-without-meaning: {body}"
    );
    assert_eq!(
        body.matches("sentence-translate-link").count(),
        1,
        "case translate-without-meaning: translate icon should appear once: {body}"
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
