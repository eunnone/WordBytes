//! Term panel assembly: loading a vocabulary entry by ID or key and
//! enriching it with base-word, compound, separable-verb and likely-name
//! hints for the reader panel. Extracted from the reader handler so the
//! orchestration is testable without HTTP.

use crate::domain::frequency_rank_class;
use crate::i18n::Lang;
use crate::models::{Pos, Status, Term};
use crate::repo::TermRepo;
use crate::text::{
    base_verb_candidates, find_imperative_prefix, imperative_base_candidates, select_candidate,
    LemmaCandidate,
};

/// Maps a stored gender value to its article and the shared badge class.
pub fn article_for_gender(gender: Option<&str>) -> Option<(&'static str, &'static str)> {
    match gender
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("masculine" | "m" | "maskulin" | "der") => Some(("der", "article-der")),
        Some("feminine" | "f" | "feminin" | "die") => Some(("die", "article-die")),
        Some("neuter" | "n" | "neutral" | "sächlich" | "saechlich" | "das") => {
            Some(("das", "article-das"))
        }
        _ => None,
    }
}

/// A selectable status option in the vocabulary panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusOption {
    pub value: i32,
    pub label: String,
    pub css_class: String,
    pub checked: bool,
}

/// A selectable part-of-speech option in the vocabulary panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PosOption {
    pub value: String,
    pub label: String,
    pub selected: bool,
}

/// Another vocabulary sense with the same spelling (e.g. the noun next to
/// the verb). Listed in the panel so the user can switch between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiblingSenseView {
    pub id: i64,
    pub text: String,
    pub pos_label: String,
    pub status_label: String,
    pub status_class: String,
    pub url: String,
}

/// A base word reconstructed from a zu-infinitive or a ge- participle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseHint {
    pub text: String,
    pub meaning: String,
}

/// One readable part of a compound-noun hint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompoundPartView {
    pub text: String,
    pub meaning: String,
    pub status_class: String,
    pub status_label: String,
    pub gender: String,
}

/// A verified separable-verb banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeparableHintView {
    pub prefix: String,
    pub verb: String,
    pub combined: String,
    pub meaning: String,
    pub open_url: String,
}

/// Everything the panel template needs to render.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermPanelView {
    pub term: Term,
    pub attributes: Vec<(String, String)>,
    pub action_url: String,
    pub is_new: bool,
    pub statuses: Vec<StatusOption>,
    pub pos_options: Vec<PosOption>,
    pub siblings: Vec<SiblingSenseView>,
    pub parent: Option<Term>,
    pub parent_url: String,
    pub forms_count: i64,
    pub base_hint: Option<BaseHint>,
    pub compound_hint: Option<Vec<CompoundPartView>>,
    pub separable_hint: Option<SeparableHintView>,
    pub sentence: String,
    pub sentence_index: usize,
    pub article_label: String,
    pub article_class: String,
    pub text_id: i64,
    pub likely_name: bool,
    pub frequency_rank_display: Option<i64>,
    pub frequency_rank_is_base: bool,
    pub frequency_rank_class: String,
    pub frequency_editable: bool,
    pub context: String,
    pub parent_error: String,
    pub form_error: String,
    pub meaning_missing: bool,
    pub lookup_url: String,
    /// Google Translate URL for the clicked word's sentence (empty when absent).
    pub translation_url: String,
    /// Ranked grammar chips for the clicked word's sentence.
    pub grammar_matches: Vec<crate::grammar::GrammarMatchView>,
    /// The sentence split around the top grammar match for highlighting.
    pub grammar_sentence: Option<crate::grammar::GrammarSentenceView>,
}

/// Builds the POS choices of the panel form: unknown first, then all
/// canonical parts of speech.
fn pos_options_for(current: Option<&str>, lang: Lang) -> Vec<PosOption> {
    let current = current.map(|value| value.trim().to_ascii_lowercase());
    let mut options = vec![PosOption {
        value: String::new(),
        label: lang.pick("Unknown", "Unbekannt").to_string(),
        selected: current.as_deref().is_none_or(str::is_empty),
    }];
    for pos in Pos::ALL {
        options.push(PosOption {
            value: pos.key().to_string(),
            label: pos.label(lang).to_string(),
            selected: current.as_deref() == Some(pos.key()),
        });
    }
    options
}

fn sibling_senses(
    conn: &rusqlite::Connection,
    term: &Term,
    lang: Lang,
    context: &str,
    text_id: Option<i64>,
    sentence: &str,
    sentence_index: Option<usize>,
) -> anyhow::Result<Vec<SiblingSenseView>> {
    if term.id <= 0 {
        return Ok(Vec::new());
    }
    let mut siblings = Vec::new();
    for sibling in TermRepo::new(conn).find_all_by_lc(&term.text_lc)? {
        if sibling.id == term.id {
            continue;
        }
        let mut url = format!("/terms/{}/panel?context={}", sibling.id, context);
        if !sentence.trim().is_empty() {
            url.push_str(&format!("&sentence={}", urlencoding::encode(sentence.trim())));
        }
        if let Some(index) = sentence_index {
            url.push_str(&format!("&sentence_index={index}"));
        }
        if let Some(text_id) = text_id.filter(|id| *id > 0) {
            url.push_str(&format!("&text_id={text_id}"));
        }
        let pos_label = sibling
            .pos
            .as_deref()
            .and_then(Pos::from_key)
            .map(|pos| pos.label(lang))
            .unwrap_or(lang.pick("Unknown", "Unbekannt"))
            .to_string();
        siblings.push(SiblingSenseView {
            id: sibling.id,
            text: sibling.text.clone(),
            pos_label,
            status_label: sibling.status.label(lang).to_string(),
            status_class: sibling.status.css_class().to_string(),
            url,
        });
    }
    Ok(siblings)
}

/// Builds the display options for all four statuses.
fn status_options(current: Status, lang: Lang) -> Vec<StatusOption> {
    Status::all()
        .into_iter()
        .map(|status| StatusOption {
            value: status.as_i32(),
            label: status.label(lang).to_string(),
            css_class: status.css_class().to_string(),
            checked: status == current,
        })
        .collect()
}

/// Identifies which vocabulary row a panel request is for.
pub enum PanelTarget {
    Id(i64),
    Key(String),
}

/// Shared loader for both panel routes.
#[allow(clippy::too_many_arguments)]
pub fn build_panel(
    conn: &rusqlite::Connection,
    target: PanelTarget,
    text: String,
    lang: Lang,
    sentence: &str,
    sentence_index: Option<usize>,
    context: &str,
    text_id: Option<i64>,
) -> anyhow::Result<Option<TermPanelView>> {
    let repo = TermRepo::new(conn);
    let term = match &target {
        PanelTarget::Id(id) => repo.find_by_ids(&[*id])?.into_iter().next(),
        PanelTarget::Key(key) => repo.find_by_lc(key)?,
    };
    let Some(term) = term else {
        return match target {
            PanelTarget::Id(_) => Ok(None),
            PanelTarget::Key(key) => new_panel_view(
                conn,
                text,
                key,
                lang,
                sentence,
                context,
                text_id,
                sentence,
                sentence_index,
            )
            .map(Some),
        };
    };
    let mut panel = panel_view(
        conn,
        term,
        lang,
        String::new(),
        context,
        text_id,
        sentence,
        sentence_index,
    )?;
    apply_sentence_fallback(&mut panel, sentence);
    Ok(Some(panel))
}

/// Options for the shared term enrichment used by the panel and quick lookup.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EnrichOptions<'a> {
    pub context: &'a str,
    pub text_id: Option<i64>,
    pub sentence: &'a str,
    pub sentence_index: Option<usize>,
    pub inherit_meaning_for_imperative: bool,
    pub check_likely_name: bool,
}

/// Shared enrichment for the term panel and quick lookup: parent, attributes,
/// article/gender, inherited rank, likely-name marker, and hint banners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TermEnrichment {
    pub parent: Option<Term>,
    pub attributes: Vec<(String, String)>,
    pub forms_count: i64,
    pub article_label: String,
    pub article_class: String,
    pub frequency_rank: Option<i64>,
    pub frequency_rank_is_base: bool,
    pub frequency_rank_class: String,
    pub likely_name: bool,
    pub base_hint: Option<BaseHint>,
    pub compound_hint: Option<Vec<CompoundPartView>>,
    pub separable_hint: Option<SeparableHintView>,
}

/// Loads the shared display data and hints for one term (existing or new).
pub(crate) fn enrich_term(
    conn: &rusqlite::Connection,
    term: &Term,
    lang: Lang,
    options: &EnrichOptions<'_>,
) -> anyhow::Result<TermEnrichment> {
    let repo = TermRepo::new(conn);
    let parent = match term.parent_id {
        Some(parent_id) => repo.find_by_ids(&[parent_id])?.into_iter().next(),
        None => None,
    };
    let (attributes, parent_attributes) = if term.id > 0 {
        let mut attribute_ids = vec![term.id];
        if let Some(parent) = &parent {
            attribute_ids.push(parent.id);
        }
        let mut attributes_by_id = repo.attributes_for_ids(&attribute_ids)?;
        let attributes = attributes_by_id.remove(&term.id).unwrap_or_default();
        let parent_attributes = parent
            .as_ref()
            .and_then(|parent| attributes_by_id.remove(&parent.id))
            .unwrap_or_default();
        (attributes, parent_attributes)
    } else {
        (Vec::new(), Vec::new())
    };
    let own_gender = attributes
        .iter()
        .find(|(key, _)| key == "gender")
        .map(|(_, value)| value.as_str())
        .filter(|value| !value.trim().is_empty());
    let gender = match own_gender {
        Some(value) => Some(value.to_string()),
        None => parent_attributes
            .into_iter()
            .find(|(key, _)| key == "gender")
            .map(|(_, value)| value)
            .filter(|value| !value.trim().is_empty()),
    };
    let (mut article_label, mut article_class) = article_for_gender(gender.as_deref())
        .map(|(label, class)| (label.to_string(), class.to_string()))
        .unwrap_or_default();
    let forms_count = if term.id > 0 {
        repo.child_count(term.id)?
    } else {
        0
    };
    let (frequency_rank, frequency_rank_is_base) = match &parent {
        Some(parent) => (parent.frequency_rank, true),
        None => (term.frequency_rank, false),
    };
    let frequency_rank_class = frequency_rank
        .map(frequency_rank_class)
        .unwrap_or("")
        .to_string();
    let hints_enabled = term.status != Status::Ignored;
    let own_meaning_missing = term.meaning.trim().is_empty();
    let allow_imperative = if options.inherit_meaning_for_imperative {
        own_meaning_missing
            && parent
                .as_ref()
                .is_none_or(|parent| parent.meaning.trim().is_empty())
    } else {
        own_meaning_missing
    };
    let base_hint_enabled =
        hints_enabled && term.parent_id.is_none() && (term.id == 0 || forms_count == 0);
    let base_hint = if base_hint_enabled {
        find_base_hint(
            conn,
            &term.text_lc,
            &term.text,
            term.id,
            options.sentence,
            options.sentence_index,
            allow_imperative,
            options.text_id,
        )?
    } else {
        None
    };
    let compound_hint = if hints_enabled {
        compound_hint_view(conn, &term.text_lc, &term.text, lang)?
    } else {
        None
    };
    if article_class.is_empty() {
        if let Some(part) = compound_hint.as_ref().and_then(|parts| parts.last()) {
            if let Some((label, class)) = article_for_gender(Some(part.gender.as_str())) {
                article_label = label.to_string();
                article_class = class.to_string();
            }
        }
    }
    let likely_name_candidate = options.check_likely_name
        && hints_enabled
        && options.text_id.is_some_and(|id| id > 0)
        && frequency_rank.is_none()
        && is_capitalized(&term.text);
    let likely_name = if likely_name_candidate {
        crate::repo::LemmaRepo::new(conn)
            .is_likely_name(options.text_id.unwrap_or_default(), &term.text_lc)?
    } else {
        false
    };
    let separable_hint = if hints_enabled
        && should_try_separable(&term.text, options.sentence, options.sentence_index)
    {
        separable_hint_view(
            conn,
            options.sentence,
            options.sentence_index,
            &term.text_lc,
            options.context,
            options.text_id,
        )?
    } else {
        None
    };
    let base_hint = without_separable_duplicate(base_hint, &separable_hint);
    Ok(TermEnrichment {
        parent,
        attributes,
        forms_count,
        article_label,
        article_class,
        frequency_rank,
        frequency_rank_is_base,
        frequency_rank_class,
        likely_name,
        base_hint,
        compound_hint,
        separable_hint,
    })
}

/// Builds the panel view for a stored vocabulary entry.
#[allow(clippy::too_many_arguments)]
pub fn panel_view(
    conn: &rusqlite::Connection,
    mut term: Term,
    lang: Lang,
    parent_error: String,
    context: &str,
    text_id: Option<i64>,
    sentence: &str,
    sentence_index: Option<usize>,
) -> anyhow::Result<TermPanelView> {
    let enrichment = enrich_term(
        conn,
        &term,
        lang,
        &EnrichOptions {
            context,
            text_id,
            sentence,
            sentence_index,
            inherit_meaning_for_imperative: true,
            check_likely_name: true,
        },
    )?;
    let parent = enrichment.parent;
    // A form shares its base word's meaning and example sentence: the base
    // value wins where set, otherwise the form's own shows. Saving writes
    // the shared text back to the base (see families::set_family_texts).
    if let Some(parent) = &parent {
        if !parent.meaning.trim().is_empty() {
            term.meaning = parent.meaning.clone();
        }
        if !parent.example_sentence.trim().is_empty() {
            term.example_sentence = parent.example_sentence.clone();
        }
    }
    let parent_url = parent
        .as_ref()
        .map(|parent| {
            let mut url = format!("/terms/{}/panel?context={}", parent.id, context);
            if !sentence.trim().is_empty() {
                url.push_str(&format!(
                    "&sentence={}",
                    urlencoding::encode(sentence.trim())
                ));
            }
            if let Some(index) = sentence_index {
                url.push_str(&format!("&sentence_index={index}"));
            }
            if let Some(text_id) = text_id.filter(|id| *id > 0) {
                url.push_str(&format!("&text_id={text_id}"));
            }
            url
        })
        .unwrap_or_default();
    // The article badge above the heading already shows a recognized gender,
    // and the Part of speech dropdown now owns `pos`; hide those raw
    // attributes from the generic attribute list.
    let hide_gender = !enrichment.article_class.is_empty();
    let attributes: Vec<(String, String)> = enrichment
        .attributes
        .into_iter()
        .filter(|(key, _)| key != "pos" && !(hide_gender && key == "gender"))
        .collect();
    let action_url = format!("/terms/{}", term.id);
    let statuses = status_options(term.status, lang);
    let frequency_editable =
        context != "reader" && context != "player" && term.parent_id.is_none();
    let pos_options = pos_options_for(term.pos.as_deref(), lang);
    let siblings = sibling_senses(
        conn,
        &term,
        lang,
        context,
        text_id,
        sentence,
        sentence_index,
    )?;
    let meaning_missing = term.meaning.trim().is_empty();
    let (grammar_matches, grammar_sentence) = crate::grammar::detect_grammar_for_panel(sentence);
    Ok(TermPanelView {
        term,
        attributes,
        action_url,
        is_new: false,
        grammar_matches,
        grammar_sentence,
        statuses,
        pos_options,
        siblings,
        parent,
        parent_url,
        forms_count: enrichment.forms_count,
        base_hint: enrichment.base_hint,
        compound_hint: enrichment.compound_hint,
        separable_hint: enrichment.separable_hint,
        sentence: sentence.to_string(),
        sentence_index: sentence_index.unwrap_or(0),
        article_label: enrichment.article_label,
        article_class: enrichment.article_class,
        text_id: text_id.unwrap_or(0),
        likely_name: enrichment.likely_name,
        frequency_rank_display: enrichment.frequency_rank,
        frequency_rank_is_base: enrichment.frequency_rank_is_base,
        frequency_rank_class: enrichment.frequency_rank_class,
        // Only base words carry a rank, so only they get the rank field;
        // a form's panel shows its base word's rank as a read-only badge.
        frequency_editable,
        context: context.to_string(),
        parent_error,
        form_error: String::new(),
        meaning_missing,
        lookup_url: String::new(),
        translation_url: crate::services::translate::sentence_translate_url(sentence),
    })
}

/// Fills in the example sentence from the reader only if the vocabulary entry
/// does not yet have its own example sentence. This way a click never
/// overwrites a deliberately maintained phrasing.
fn apply_sentence_fallback(panel: &mut TermPanelView, sentence: &str) {
    let sentence = trim_sentence_quotes(sentence);
    if !sentence.is_empty() && panel.term.example_sentence.trim().is_empty() {
        panel.term.example_sentence = sentence;
    }
}

/// Removes quotation marks and brackets around an automatically filled
/// sentence while leaving the inner text intact. The raw sentence is still
/// used for token indices and separable-verb detection.
fn trim_sentence_quotes(sentence: &str) -> String {
    let mut text = sentence.trim();
    while let Some(first) = text.chars().next() {
        if is_sentence_edge_quote(first) {
            text = &text[first.len_utf8()..];
        } else {
            break;
        }
    }
    while let Some(last) = text.chars().last() {
        if is_sentence_edge_quote(last) {
            text = &text[..text.len() - last.len_utf8()];
        } else {
            break;
        }
    }
    text.trim().to_string()
}

fn is_sentence_edge_quote(character: char) -> bool {
    matches!(
        character,
        '"' | '“'
            | '”'
            | '„'
            | '»'
            | '«'
            | '\''
            | '‘'
            | '’'
            | '‚'
            | '('
            | ')'
            | '['
            | ']'
            | '{'
            | '}'
    )
}

/// Builds the panel view for a word that does not yet have a vocabulary row.
#[allow(clippy::too_many_arguments)]
fn new_panel_view(
    conn: &rusqlite::Connection,
    text: String,
    key: String,
    lang: Lang,
    example_sentence: &str,
    context: &str,
    text_id: Option<i64>,
    sentence: &str,
    sentence_index: Option<usize>,
) -> anyhow::Result<TermPanelView> {
    let status = Status::Unknown;
    let term = Term {
        id: 0,
        text,
        text_lc: key,
        meaning: String::new(),
        example_sentence: trim_sentence_quotes(example_sentence),
        frequency_rank: None,
        status,
        parent_id: None,
        pos: None,
    };
    let enrichment = enrich_term(
        conn,
        &term,
        lang,
        &EnrichOptions {
            context,
            text_id,
            sentence,
            sentence_index,
            inherit_meaning_for_imperative: true,
            check_likely_name: true,
        },
    )?;
    let (grammar_matches, grammar_sentence) = crate::grammar::detect_grammar_for_panel(sentence);
    Ok(TermPanelView {
        term,
        attributes: Vec::new(),
        action_url: "/terms".to_string(),
        is_new: true,
        grammar_matches,
        grammar_sentence,
        statuses: status_options(status, lang),
        pos_options: pos_options_for(None, lang),
        siblings: Vec::new(),
        parent: None,
        forms_count: enrichment.forms_count,
        parent_url: String::new(),
        base_hint: enrichment.base_hint,
        compound_hint: enrichment.compound_hint,
        separable_hint: enrichment.separable_hint,
        sentence: sentence.to_string(),
        sentence_index: sentence_index.unwrap_or(0),
        article_label: enrichment.article_label,
        article_class: enrichment.article_class,
        text_id: text_id.unwrap_or(0),
        likely_name: enrichment.likely_name,
        frequency_rank_display: enrichment.frequency_rank,
        frequency_rank_is_base: enrichment.frequency_rank_is_base,
        frequency_rank_class: enrichment.frequency_rank_class,
        frequency_editable: false,
        context: context.to_string(),
        parent_error: String::new(),
        form_error: String::new(),
        meaning_missing: true,
        lookup_url: String::new(),
        translation_url: crate::services::translate::sentence_translate_url(sentence),
    })
}

/// True when the first character is uppercase.
pub(crate) fn is_capitalized(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_uppercase)
}

/// A separable verb cannot be the capitalized mid-sentence token, so skip the
/// sentence scan before tokenizing in that common case.
pub(crate) fn should_try_separable(
    surface: &str,
    sentence: &str,
    sentence_index: Option<usize>,
) -> bool {
    !sentence.trim().is_empty()
        && !(is_capitalized(surface) && sentence_index.is_some_and(|index| index > 0))
}

/// Drops a base hint that merely repeats the verified separable verb:
/// `Hör auf …` can rebuild `aufhören` both ways, and one banner is enough.
pub(crate) fn without_separable_duplicate(
    base_hint: Option<BaseHint>,
    separable: &Option<SeparableHintView>,
) -> Option<BaseHint> {
    match (&base_hint, separable) {
        (Some(hint), Some(separable))
            if crate::text::normalize_key(&hint.text)
                == crate::text::normalize_key(&separable.combined) =>
        {
            None
        }
        _ => base_hint,
    }
}

/// Looks for a stored base verb behind a zu-infinitive or ge- participle,
/// and — when `allow_imperative` and the word stands in imperative position
/// (first in its sentence, see `find_imperative_prefix`) — behind an
/// imperative stem, combined with a following separable prefix when there
/// is one (`Hör auf …` → `aufhören`, `Kämm dir …` → `kämmen`). Imperative
/// guesses are ambiguous (any sentence-initial noun looks similar), so
/// they are only offered when the caller allows them: words already saved
/// with a meaning keep their meaning and get no imperative guess.
/// Falls back to the lemma index when the form rules found nothing: a stored
/// lemma that exists as a base word is offered as a hint. The book's own
/// entries are tried first, then the corpus-wide index.
fn lemma_base_hint(
    conn: &rusqlite::Connection,
    key: &str,
    text_id: Option<i64>,
    current_id: i64,
) -> anyhow::Result<Option<BaseHint>> {
    let lemma_repo = crate::repo::LemmaRepo::new(conn);
    let mut entries = match text_id.filter(|id| *id > 0) {
        Some(text_id) => lemma_repo.entries_for_text_surface(text_id, key)?,
        None => Vec::new(),
    };
    entries.extend(lemma_repo.all_for_surface(key)?);
    if entries.is_empty() {
        return Ok(None);
    }
    let repo = TermRepo::new(conn);
    let term_pos = match current_id {
        0 => None,
        id => repo
            .find_by_ids(&[id])?
            .into_iter()
            .next()
            .map(|term| {
                term.pos
                    .or_else(|| repo.attribute_value(term.id, "pos").ok().flatten())
            })
            .unwrap_or(None),
    };
    let candidates: Vec<LemmaCandidate> = entries
        .iter()
        .map(|entry| LemmaCandidate {
            surface_key: entry.surface_key.clone(),
            lemma_key: entry.lemma_key.clone(),
            lemma_display: entry.lemma_display.clone(),
            pos: entry.pos.clone(),
            hits: entry.hits,
        })
        .collect();
    let Some(chosen) = select_candidate(term_pos.as_deref(), key, &candidates) else {
        return Ok(None);
    };
    if chosen.lemma_key.is_empty() {
        return Ok(None);
    }
    let Some(term) = repo.find_by_lc(&chosen.lemma_key)? else {
        return Ok(None);
    };
    let base = match term.parent_id {
        None => term,
        Some(parent_id) => {
            let Some(parent) = repo.find_by_ids(&[parent_id])?.into_iter().next() else {
                return Ok(None);
            };
            if parent.parent_id.is_some() {
                return Ok(None);
            }
            parent
        }
    };
    if base.id == current_id || base.text_lc == key {
        return Ok(None);
    }
    Ok(Some(BaseHint {
        text: base.text.clone(),
        meaning: base.meaning.trim().to_string(),
    }))
}

/// True when the surface is known (from the term or the lemma index) to be a
/// noun/proper noun. Imperative guesses must not fire on sentence-initial
/// nouns such as `Reise` (journey) or `Frage` (question).
fn surface_is_nominal(
    conn: &rusqlite::Connection,
    key: &str,
    current_id: i64,
    text_id: Option<i64>,
) -> anyhow::Result<bool> {
    let repo = TermRepo::new(conn);
    let term = if current_id > 0 {
        repo.find_by_ids(&[current_id])?.into_iter().next()
    } else {
        repo.find_by_lc(key)?
    };
    if let Some(term) = term {
        let raw_pos = term
            .pos
            .or_else(|| repo.attribute_value(term.id, "pos").ok().flatten());
        if let Some(pos) = raw_pos
            .as_deref()
            .and_then(|value| Pos::from_key(value).or_else(|| Pos::from_attribute(value)))
        {
            return Ok(matches!(pos, Pos::Noun | Pos::ProperNoun));
        }
    }

    let lemma_repo = crate::repo::LemmaRepo::new(conn);
    let mut entries = match text_id.filter(|id| *id > 0) {
        Some(text_id) => lemma_repo.entries_for_text_surface(text_id, key)?,
        None => Vec::new(),
    };
    entries.extend(lemma_repo.all_for_surface(key)?);
    let mut votes = std::collections::HashMap::<Pos, i64>::new();
    for entry in &entries {
        let Some(pos) = entry.pos.as_deref().and_then(Pos::from_tag) else {
            continue;
        };
        *votes.entry(pos).or_default() += entry.hits.max(1);
    }
    let dominant = votes
        .into_iter()
        .max_by_key(|(pos, hits)| (*hits, pos.key()));
    Ok(dominant.is_some_and(|(pos, _)| matches!(pos, Pos::Noun | Pos::ProperNoun)))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn find_base_hint(
    conn: &rusqlite::Connection,
    key: &str,
    surface: &str,
    current_id: i64,
    sentence: &str,
    sentence_index: Option<usize>,
    allow_imperative: bool,
    text_id: Option<i64>,
) -> anyhow::Result<Option<BaseHint>> {
    let allow_participle = surface
        .chars()
        .next()
        .is_none_or(|first| !first.is_uppercase());
    let mut candidates = base_verb_candidates(key, allow_participle);
    if allow_imperative && !surface_is_nominal(conn, key, current_id, text_id)? {
        if let Some(prefix) = find_imperative_prefix(sentence, sentence_index, key) {
            let stems = imperative_base_candidates(key);
            if let Some(prefix) = &prefix {
                for stem in &stems {
                    candidates.push(format!("{prefix}{stem}"));
                }
            }
            candidates.extend(stems);
        }
    }
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|candidate| seen.insert(candidate.clone()));
    if !candidates.is_empty() {
        let terms = TermRepo::new(conn).find_by_lcs(&candidates)?;
        for candidate in &candidates {
            if candidate == key {
                continue;
            }
            if let Some(term) = terms.iter().find(|term| &term.text_lc == candidate) {
                if term.id == current_id || term.parent_id.is_some() {
                    continue;
                }
                return Ok(Some(BaseHint {
                    text: term.text.clone(),
                    meaning: term.meaning.trim().to_string(),
                }));
            }
        }
    }
    if let Some(hint) = lemma_base_hint(conn, key, text_id, current_id)? {
        return Ok(Some(hint));
    }
    Ok(None)
}

/// Builds the compact compound hint used by plain hover in the reader.
/// Ignored words stay hint-free, matching the panel and quick lookup.
pub fn compound_hover_hint(
    conn: &rusqlite::Connection,
    word_lc: &str,
    surface: &str,
    lang: Lang,
) -> anyhow::Result<Option<Vec<CompoundPartView>>> {
    if let Some(term) = TermRepo::new(conn).find_by_lc(word_lc)? {
        if term.status == Status::Ignored {
            return Ok(None);
        }
    }
    compound_hint_view(conn, word_lc, surface, lang)
}

/// Builds the template-friendly compound hint for an unknown word.
pub(crate) fn compound_hint_view(
    conn: &rusqlite::Connection,
    word_lc: &str,
    surface: &str,
    lang: Lang,
) -> anyhow::Result<Option<Vec<CompoundPartView>>> {
    let Some(parts) = crate::services::compound_hint(conn, word_lc, surface)? else {
        return Ok(None);
    };
    Ok(Some(
        parts
            .into_iter()
            .map(|part| CompoundPartView {
                text: part.text,
                meaning: part.meaning,
                status_class: part.status.css_class().to_string(),
                status_label: part.status.label(lang).to_string(),
                gender: part.gender.unwrap_or_default(),
            })
            .collect(),
    ))
}

/// Builds the verified separable-verb banner, if the sentence has one.
pub(crate) fn separable_hint_view(
    conn: &rusqlite::Connection,
    sentence: &str,
    sentence_index: Option<usize>,
    clicked_key: &str,
    context: &str,
    text_id: Option<i64>,
) -> anyhow::Result<Option<SeparableHintView>> {
    let Some(hint) =
        crate::services::separable_verb_hint(conn, sentence, sentence_index, clicked_key)?
    else {
        return Ok(None);
    };
    let mut open_url = format!("/terms/{}/panel?context={}", hint.term_id, context);
    if let Some(text_id) = text_id.filter(|id| *id > 0) {
        open_url.push_str(&format!("&text_id={text_id}"));
    }
    Ok(Some(SeparableHintView {
        prefix: hint.prefix,
        verb: hint.verb,
        combined: hint.combined,
        meaning: hint.meaning,
        open_url,
    }))
}
