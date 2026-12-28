//! Read-only quick lookup for the hovered reader word: the same meaning,
//! compound and separable-verb recognition as the term panel, without
//! opening (or mutating) the panel.

use anyhow::Result;
use rusqlite::Connection;

use crate::i18n::Lang;
use crate::models::{Status, Term};
use crate::repo::TermRepo;
use crate::services::panel::{
    enrich_term, BaseHint, CompoundPartView, EnrichOptions, SeparableHintView,
};

/// Everything the quick-lookup popup template needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickLookupView {
    pub key: String,
    pub text: String,
    pub exists: bool,
    pub status_class: String,
    pub status_label: String,
    pub article_label: String,
    pub article_class: String,
    pub frequency_rank: Option<i64>,
    pub frequency_rank_class: String,
    pub frequency_rank_is_base: bool,
    pub meaning: String,
    pub base_word: Option<String>,
    pub compound_parts: Option<Vec<CompoundPartView>>,
    pub separable: Option<SeparableHintView>,
    pub base_hint: Option<BaseHint>,
    pub panel_url: String,
    pub lookup_url: String,
}

/// Builds the popup view for one hovered word. The sentence and its index
/// drive separable-verb detection exactly like a panel click; pass an
/// empty sentence outside the reader.
pub fn quick_lookup(
    conn: &Connection,
    key: &str,
    text: &str,
    lang: Lang,
    sentence: &str,
    sentence_index: Option<usize>,
    text_id: Option<i64>,
) -> Result<QuickLookupView> {
    let repo = TermRepo::new(conn);
    let term = repo.find_by_lc(key)?;
    match term {
        Some(term) => quick_lookup_for_term(conn, term, lang, sentence, sentence_index, text_id),
        None => quick_lookup_for_new(conn, key, text, lang, sentence, sentence_index, text_id),
    }
}

fn quick_lookup_for_term(
    conn: &Connection,
    term: Term,
    lang: Lang,
    sentence: &str,
    sentence_index: Option<usize>,
    text_id: Option<i64>,
) -> Result<QuickLookupView> {
    let enrichment = enrich_term(
        conn,
        &term,
        lang,
        &EnrichOptions {
            context: "reader",
            text_id,
            sentence,
            sentence_index,
            inherit_meaning_for_imperative: false,
            check_likely_name: false,
        },
    )?;
    // The base word's meaning wins over a form-level copy.
    let parent_meaning = enrichment
        .parent
        .as_ref()
        .map(|parent| parent.meaning.trim().to_string())
        .unwrap_or_default();
    let meaning = if !parent_meaning.is_empty() {
        parent_meaning
    } else {
        term.meaning.trim().to_string()
    };
    let panel_url = panel_url_for_existing(term.id, sentence, sentence_index, text_id);
    Ok(QuickLookupView {
        key: term.text_lc.clone(),
        text: term.text.clone(),
        exists: true,
        status_class: term.status.css_class().to_string(),
        status_label: term.status.label(lang).to_string(),
        article_label: enrichment.article_label,
        article_class: enrichment.article_class,
        frequency_rank: enrichment.frequency_rank,
        frequency_rank_class: enrichment.frequency_rank_class,
        frequency_rank_is_base: enrichment.frequency_rank_is_base,
        meaning,
        base_word: enrichment.parent.map(|parent| parent.text),
        compound_parts: enrichment.compound_hint,
        separable: enrichment.separable_hint,
        base_hint: enrichment.base_hint,
        panel_url,
        lookup_url: String::new(),
    })
}

fn quick_lookup_for_new(
    conn: &Connection,
    key: &str,
    text: &str,
    lang: Lang,
    sentence: &str,
    sentence_index: Option<usize>,
    text_id: Option<i64>,
) -> Result<QuickLookupView> {
    let display = if text.trim().is_empty() {
        key.to_string()
    } else {
        text.to_string()
    };
    let term = Term {
        id: 0,
        text: display.clone(),
        text_lc: key.to_string(),
        meaning: String::new(),
        example_sentence: String::new(),
        frequency_rank: None,
        status: Status::Unknown,
        parent_id: None,
        pos: None,
    };
    let enrichment = enrich_term(
        conn,
        &term,
        lang,
        &EnrichOptions {
            context: "reader",
            text_id,
            sentence,
            sentence_index,
            inherit_meaning_for_imperative: true,
            check_likely_name: false,
        },
    )?;
    let status = Status::Unknown;
    Ok(QuickLookupView {
        key: key.to_string(),
        text: display.clone(),
        exists: false,
        status_class: status.css_class().to_string(),
        status_label: status.label(lang).to_string(),
        article_label: enrichment.article_label,
        article_class: enrichment.article_class,
        frequency_rank: None,
        frequency_rank_class: String::new(),
        frequency_rank_is_base: false,
        meaning: String::new(),
        base_word: None,
        compound_parts: enrichment.compound_hint,
        separable: enrichment.separable_hint,
        base_hint: enrichment.base_hint,
        panel_url: panel_url_for_new(key, &display, sentence, sentence_index, text_id),
        lookup_url: String::new(),
    })
}

fn panel_url_for_existing(
    term_id: i64,
    sentence: &str,
    sentence_index: Option<usize>,
    text_id: Option<i64>,
) -> String {
    let mut url = format!("/terms/{term_id}/panel?context=reader");
    push_sentence_params(&mut url, sentence, sentence_index);
    if let Some(text_id) = text_id.filter(|id| *id > 0) {
        url.push_str(&format!("&text_id={text_id}"));
    }
    url
}

fn panel_url_for_new(
    key: &str,
    text: &str,
    sentence: &str,
    sentence_index: Option<usize>,
    text_id: Option<i64>,
) -> String {
    let mut url = format!(
        "/terms/panel?key={}&text={}&context=reader",
        urlencoding::encode(key),
        urlencoding::encode(text)
    );
    push_sentence_params(&mut url, sentence, sentence_index);
    if let Some(text_id) = text_id.filter(|id| *id > 0) {
        url.push_str(&format!("&text_id={text_id}"));
    }
    url
}

fn push_sentence_params(url: &mut String, sentence: &str, sentence_index: Option<usize>) {
    if !sentence.trim().is_empty() {
        url.push_str(&format!(
            "&sentence={}",
            urlencoding::encode(sentence.trim())
        ));
    }
    if let Some(index) = sentence_index {
        url.push_str(&format!("&sentence_index={index}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::TermRepo;

    fn setup() -> (tempfile::TempDir, crate::db::Pool) {
        crate::db::test_pool()
    }

    #[test]
    fn known_word_shows_own_meaning_rank_and_status() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("Haus", "house", "", Some(10), Status::Known, &[])
            .unwrap();
        let view = quick_lookup(&conn, "haus", "Haus", Lang::De, "", None, Some(1)).unwrap();
        assert!(view.exists);
        assert_eq!(view.meaning, "house");
        assert_eq!(view.frequency_rank, Some(10));
        assert!(!view.frequency_rank_is_base);
        assert_eq!(view.status_class, "status-known");
        assert!(view.panel_url.contains("/panel?context=reader"));
    }

    #[test]
    fn form_inherits_base_meaning_and_rank() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "", Some(10), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap();
        let haeuser = repo.find_by_lc("häuser").unwrap().unwrap();
        conn.execute(
            "UPDATE terms SET parent_id = ?1 WHERE id = ?2",
            [haus.id, haeuser.id],
        )
        .unwrap();
        let view = quick_lookup(&conn, "häuser", "Häuser", Lang::De, "", None, None).unwrap();
        assert_eq!(view.meaning, "house");
        assert_eq!(view.base_word.as_deref(), Some(haus.text.as_str()));
        assert_eq!(view.frequency_rank, Some(10));
        assert!(view.frequency_rank_is_base);
    }

    #[test]
    fn unknown_word_reports_missing_and_finds_compound_parts() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Bahn", "railway", "", Some(800), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Hof", "yard", "", Some(1200), Status::Unknown, &[])
            .unwrap();
        let view = quick_lookup(&conn, "bahnhof", "Bahnhof", Lang::De, "", None, None).unwrap();
        assert!(!view.exists);
        let parts = view.compound_parts.expect("compound parts");
        let texts: Vec<&str> = parts.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Bahn", "Hof"]);
        assert!(view.panel_url.starts_with("/terms/panel?key=bahnhof"));
    }

    #[test]
    fn separable_verb_is_verified_against_the_vocabulary() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("aufstehen", "to stand up", "", None, Status::Unknown, &[])
            .unwrap();
        let hit = quick_lookup(
            &conn,
            "stand",
            "stand",
            Lang::De,
            "Er stand um 7 Uhr auf.",
            Some(1),
            None,
        )
        .unwrap();
        assert!(hit.separable.is_none());
        conn.execute(
            "INSERT INTO lemma_index (surface_key, lemma_key, lemma_display, pos, hits, built_at) VALUES ('stand', 'stehen', 'stehen', 'VERB', 1, '2026-12-08T00:00:00Z')",
            [],
        ).unwrap();
        let hit = quick_lookup(
            &conn,
            "stand",
            "stand",
            Lang::De,
            "Er stand um 7 Uhr auf.",
            Some(1),
            None,
        )
        .unwrap();
        let sep = hit.separable.expect("separable hint");
        assert_eq!(sep.combined, "aufstehen");
        assert_eq!(sep.meaning, "to stand up");
    }

    #[test]
    fn stored_book_lemma_offers_an_existing_base_as_hint() {
        let (_d, pool) = setup();
        let mut conn = pool.get().unwrap();
        TermRepo::new(&conn)
            .upsert_seed("antworten", "to answer", "", None, Status::Unknown, &[])
            .unwrap();
        let imported =
            crate::services::import_text(&mut conn, "T", "Er antwortete sofort.", 150).unwrap();
        crate::repo::LemmaRepo::new(&conn)
            .replace_for_text(
                imported.text_id,
                &[crate::repo::LemmaIndexEntry {
                    surface_key: "antwortete".into(),
                    lemma_key: "antworten".into(),
                    lemma_display: "antworten".into(),
                    pos: Some("VERB".into()),
                    hits: 1,
                }],
            )
            .unwrap();
        let view = quick_lookup(
            &conn,
            "antwortete",
            "antwortete",
            Lang::De,
            "Er antwortete sofort.",
            Some(1),
            Some(imported.text_id),
        )
        .unwrap();
        assert!(!view.exists);
        let hint = view.base_hint.expect("hint from stored lemma index");
        assert_eq!(hint.text, "antworten");
        assert_eq!(hint.meaning, "to answer");
    }

    #[test]
    fn imperative_hint_is_suppressed_for_known_nouns() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("reisen", "to travel", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Reise", "", "", None, Status::Unknown, &[])
            .unwrap();
        conn.execute("UPDATE terms SET pos = 'noun' WHERE text_lc = 'reise'", [])
            .unwrap();
        let view = quick_lookup(
            &conn,
            "reise",
            "Reise",
            Lang::De,
            "Reise ist schön.",
            Some(0),
            None,
        )
        .unwrap();
        assert!(view.base_hint.is_none());
    }

    #[test]
    fn strong_participle_rebuilds_the_base_verb_hint() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("lesen", "to read", "", None, Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("verkaufen", "to sell", "", None, Status::Unknown, &[])
            .unwrap();
        let view = quick_lookup(
            &conn,
            "gelesen",
            "gelesen",
            Lang::De,
            "Sie hat das Buch gelesen.",
            Some(4),
            None,
        )
        .unwrap();
        assert_eq!(view.base_hint.unwrap().text, "lesen");
        let view = quick_lookup(
            &conn,
            "verkauft",
            "verkauft",
            Lang::De,
            "Er hat das Auto verkauft.",
            Some(4),
            None,
        )
        .unwrap();
        assert_eq!(view.base_hint.unwrap().text, "verkaufen");
    }

    #[test]
    fn ignored_word_shows_meaning_without_hints() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Bahn", "railway", "", Some(800), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Hof", "yard", "", Some(1200), Status::Unknown, &[])
            .unwrap();
        repo.upsert_seed("Bahnhof", "station", "", None, Status::Ignored, &[])
            .unwrap();
        let view = quick_lookup(
            &conn,
            "bahnhof",
            "Bahnhof",
            Lang::De,
            "Er stand auf.",
            Some(1),
            None,
        )
        .unwrap();
        assert_eq!(view.meaning, "station");
        assert!(view.compound_parts.is_none());
        assert!(view.separable.is_none());
        assert!(view.base_hint.is_none());
    }

    #[test]
    fn panel_and_quick_lookup_agree_on_form_enrichment() {
        let (_d, pool) = setup();
        let conn = pool.get().unwrap();
        let repo = TermRepo::new(&conn);
        repo.upsert_seed("Haus", "house", "Das Haus.", Some(10), Status::Known, &[])
            .unwrap();
        repo.upsert_seed("Häuser", "", "", None, Status::Unknown, &[])
            .unwrap();
        let haus = repo.find_by_lc("haus").unwrap().unwrap();
        let form = repo.find_by_lc("häuser").unwrap().unwrap();
        conn.execute(
            "INSERT INTO term_attributes (term_id, key, value) VALUES (?1, 'gender', 'das')",
            [haus.id],
        )
        .unwrap();
        crate::services::families::link_parent(
            &conn,
            form.id,
            haus.id,
            crate::models::ParentSource::Manual,
        )
        .unwrap();
        let form = repo.find_by_lc("häuser").unwrap().unwrap();

        let lookup = quick_lookup(&conn, "häuser", "Häuser", Lang::De, "", None, None).unwrap();
        let panel = crate::services::panel::panel_view(
            &conn,
            form,
            Lang::De,
            String::new(),
            "reader",
            None,
            "",
            None,
        )
        .unwrap();

        assert_eq!(lookup.meaning, panel.term.meaning);
        assert_eq!(lookup.status_class, panel.term.status.css_class());
        assert_eq!(lookup.status_label, panel.term.status.label(Lang::De));
        assert_eq!(lookup.article_label, panel.article_label);
        assert_eq!(lookup.article_class, panel.article_class);
        assert_eq!(lookup.frequency_rank, panel.frequency_rank_display);
        assert_eq!(lookup.frequency_rank_is_base, panel.frequency_rank_is_base);
        assert_eq!(lookup.frequency_rank_class, panel.frequency_rank_class);
    }
}
