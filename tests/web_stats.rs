mod common;

use axum::http::StatusCode;
use common::{get, post_form, seed_terms, send, test_app, test_app_with_lang};
use wordbytes::i18n::Lang;
use wordbytes::models::{ParentSource, Status};
use wordbytes::repo::TermRepo;
use wordbytes::web::router;

#[tokio::test]
async fn stats_page_renders_german_summary_labels() {
    let t = test_app().await;
    let (status, _h, body) = send(router(t.state), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    for label in [
        "Statistik",
        "Gelesene Wörter",
        "Lesezeit",
        "Aktuelle Serie",
        "Wortschatzentwicklung",
        "Wörter nach Status",
        "Grundformen",
        "Formen",
        "Gesamt",
        "Anteil",
        "Leseaktivität",
        "Wortschatzabdeckung",
        "Letzte 7 Tage",
        "Letzte 30 Tage",
        "Top 1k",
        "Top 20k",
    ] {
        assert!(body.contains(label), "Statistikseite ohne {label:?}");
    }
    assert!(!body.contains("Top 3k"), "dropped coverage band still shown");
    assert!(!body.contains("Top 40k"), "dropped coverage band still shown");
}

#[tokio::test]
async fn stats_page_renders_english_labels() {
    let t = test_app_with_lang(Lang::En).await;
    let (status, _h, body) = send(router(t.state), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    for label in [
        "Statistics",
        "Words read",
        "Reading time",
        "Current streak",
        "Vocabulary growth",
        "Vocabulary by status",
        "Base words",
        "Forms",
        "Total",
        "Share",
        "Reading activity",
        "Vocabulary coverage",
    ] {
        assert!(body.contains(label), "statistics page missing {label:?}");
    }
}

#[tokio::test]
async fn stats_page_reflects_read_pages() {
    let t = test_app().await;
    {
        let mut conn = t.state.pool.get().unwrap();
        let summary =
            wordbytes::services::import_text(&mut conn, "T", "Haus Baum. Katze Hund.", 2).unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        conn.execute(
            "UPDATE pages SET read_at = ?1 WHERE text_id = ?2 AND page_number = 1",
            rusqlite::params![now, summary.text_id],
        )
        .unwrap();
    }

    let (status, _h, body) = send(router(t.state), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Gelesene Wörter"), "missing words heading");
    assert!(body.contains("1 / 2"), "missing page ratio: {body}");
    assert!(
        !body.contains("Seite gelesen"),
        "page hint should disappear once pages are read: {body}"
    );
}

#[tokio::test]
async fn reading_time_is_accumulated_for_the_stats_page() {
    let t = test_app().await;
    for seconds in [90, 30] {
        let (status, _h, _body) = send(
            router(t.state.clone()),
            post_form("/stats/reading-time", &format!("seconds={seconds}")),
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    {
        let conn = t.state.pool.get().unwrap();
        let total: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(seconds), 0) FROM reading_time_daily",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(total, 120);
    }

    let (status, _h, body) = send(router(t.state), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("2 Min."), "missing reading time: {body}");
    assert!(body.contains("Letzte 7 Tage"), "missing activity summary");
    assert!(
        body.contains("Seite gelesen"),
        "missing page-read hint: {body}"
    );
    // Reading time without marked pages still shows the time summary and
    // heatmap, but the daily words chart stays hidden instead of showing
    // empty bars.
    assert!(body.contains("2 Min."), "missing reading time: {body}");
    assert!(body.contains("heatmap-calendar"), "missing heatmap: {body}");
    assert!(
        !body.contains("class=\"activity-chart\""),
        "daily words chart should stay hidden without read pages: {body}"
    );
}

#[tokio::test]
async fn stats_page_shows_vocabulary_table_with_base_forms_and_shares() {
    let t = test_app().await;
    {
        let conn = t.state.pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "", "", None, Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Known, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap().id;
        let haeuser = repo.find_by_lc("häuser").unwrap().unwrap().id;
        repo.set_parent(haeuser, haus, ParentSource::Manual)
            .unwrap();
        repo.upsert_seed("Baum", "", "", None, Status::Unknown, &[])
            .unwrap();
    }

    let (status, _h, body) = send(router(t.state), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("vocabulary-summary-table"), "body: {body}");
    assert!(body.contains("status-known"), "body: {body}");
    assert!(body.contains("status-unknown"), "body: {body}");
    assert!(body.contains("66.7%"), "known share missing: {body}");
    assert!(body.contains("33.3%"), "unknown share missing: {body}");
    // The stacked figure counts base words only: Known 1 of 2, Unknown 1 of 2
    // (the linked form does not inflate the figure).
    assert!(
        body.contains("Bekannt: 1 (50.0%)"),
        "status bar should use known base words: {body}"
    );
    assert!(
        body.contains("Unbekannt: 1 (50.0%)"),
        "status bar should use unknown base words: {body}"
    );
    assert!(
        !body.contains("Bekannt: 2"),
        "forms must not inflate the status bar: {body}"
    );
}

#[tokio::test]
async fn stats_page_starts_the_growth_chart_at_the_first_active_day() {
    let t = test_app().await;
    seed_terms(&t, &[("Haus", "", None, Status::Known)]).await;
    let (status, _h, body) = send(router(t.state), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("· 2 Tage."),
        "growth window should shrink to the active days instead of padding to 7: {body}"
    );
    assert!(body.contains("growth-chart-wrap"), "body: {body}");
    assert!(body.contains("growth-y-axis"), "body: {body}");
    assert!(
        body.contains("chart-x-tick"),
        "missing x-axis ticks: {body}"
    );
    assert!(
        body.contains("stats-toggle-group"),
        "missing timeframe/series toggles: {body}"
    );
}

#[tokio::test]
async fn stats_page_renders_revamped_charts_and_derived_metrics() {
    let t = test_app_with_lang(Lang::En).await;
    seed_terms(
        &t,
        &[
            ("Haus", "", None, Status::Known),
            ("Baum", "", None, Status::Learning),
        ],
    )
    .await;
    {
        let mut conn = t.state.pool.get().unwrap();
        let summary =
            wordbytes::services::import_text(&mut conn, "T", "Haus Baum. Katze Hund.", 2).unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        conn.execute(
            "UPDATE pages SET read_at = ?1 WHERE text_id = ?2",
            rusqlite::params![now, summary.text_id],
        )
        .unwrap();
    }
    let (status, _h, _) = send(
        router(t.state.clone()),
        post_form("/stats/reading-time", "seconds=120"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, _h, body) = send(router(t.state.clone()), get("/stats")).await;
    assert_eq!(status, StatusCode::OK);
    for expected in [
        "≈ 4 words per active day",
        "≈ 2 wpm",
        "≈ 2 min per active day",
        "1 active day total",
        "bar-known",
        "stats-toggle-group",
        "series=learning",
        "Words read per day",
        "class=\"activity-chart\"",
        "data-chart-tooltip=",
        "chart-x-tick",
        "heatmap-calendar-compact",
        "heatmap-month",
        "heatmap-weekdays",
        "heatmap-day",
    ] {
        assert!(body.contains(expected), "missing {expected:?}: {body}");
    }
    let current_year = chrono::Utc::now().format("%Y-").to_string();
    assert!(
        body.contains(&current_year),
        "heatmap range labels should include the year"
    );
    assert!(
        !body.contains("activity-bar time"),
        "daily chart must only draw words-read bars: {body}"
    );

    // Series and timeframe toggles are links that re-render the growth chart.
    let (status, _h, body) = send(
        router(t.state.clone()),
        get("/stats?growth=7&series=learning"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body.contains("href=\"/stats?growth=7&#38;series=learning\" aria-current=\"true\""),
        "selected toggle should be marked active: {body}"
    );
    assert!(
        !body.contains("class=\"growth-known-line\""),
        "learning-only view must hide the known line: {body}"
    );
    assert!(
        body.contains("class=\"growth-learning-line\""),
        "learning-only view must keep the learning line: {body}"
    );
}

#[tokio::test]
async fn zero_seconds_are_ignored() {
    let t = test_app().await;
    let (status, _h, _body) = send(
        router(t.state.clone()),
        post_form("/stats/reading-time", "seconds=0"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let conn = t.state.pool.get().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM reading_time_daily", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}
