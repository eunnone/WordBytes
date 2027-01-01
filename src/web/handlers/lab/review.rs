//! Lab tool: FSRS review queue and context cards for Learning families.

use askama::Template;
use axum::extract::{Query, State};
use axum::response::{Html, Redirect};
use axum::Form;
use serde::Deserialize;

use crate::i18n::Lang;
use crate::services::{
    all_learning_cards, delete_card, distractor_meanings, enroll_term, grade_card, next_card,
    preview_intervals, review_counts, sentence_hits, set_suspended, LearningSort, ReviewCard,
    ReviewCounts, ReviewMode, ReviewQueue, ReviewRating, SentenceHit, REVIEW_SENTENCE_LIMIT,
};
use crate::web::error::{render_with_lang as render, with_conn_lang, AppError};
use crate::web::state::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct ReviewQuery {
    pub queue: Option<String>,
    pub mode: Option<String>,
    pub graded: Option<String>,
    pub days: Option<String>,
    pub enrolled: Option<String>,
    pub show_sentences: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SentencesQuery {
    pub term_id: i64,
}

#[derive(Debug, Deserialize)]
pub struct GradeForm {
    pub card_id: i64,
    pub rating: i32,
    #[serde(default)]
    pub queue: String,
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Deserialize)]
pub struct SuspendForm {
    pub card_id: i64,
    pub suspended: i32,
    #[serde(default)]
    pub queue: String,
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Deserialize)]
pub struct DeleteForm {
    pub card_id: i64,
    #[serde(default)]
    pub sort: String,
    #[serde(default)]
    pub dir: String,
}

#[derive(Debug, Deserialize)]
pub struct EnrollForm {
    pub key: String,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Clone)]
struct ChoiceView {
    text: String,
    correct: bool,
}

#[derive(Template)]
#[template(path = "partials/review_sentences.html")]
struct ReviewSentencesTemplate {
    sentences: Vec<SentenceHit>,
    lang: Lang,
}

#[derive(Template)]
#[template(path = "lab_review.html")]
struct LabReviewTemplate {
    card: Option<ReviewCard>,
    learning_cards: Vec<ReviewCard>,
    counts: ReviewCounts,
    queue_value: String,
    mode_value: String,
    sort_value: String,
    sort_descending: bool,
    notice: Option<String>,
    again_days: i64,
    hard_days: i64,
    good_days: i64,
    easy_days: i64,
    sentences: Vec<SentenceHit>,
    show_sentences: bool,
    choices: Vec<ChoiceView>,
    lang: Lang,
    active_tool: String,
}

fn shuffle_choices(
    card: &ReviewCard,
    correct: String,
    mut distractors: Vec<String>,
) -> Vec<ChoiceView> {
    let mut choices = Vec::with_capacity(distractors.len() + 1);
    let mut pool: Vec<(String, bool)> = vec![(correct, true)];
    pool.extend(distractors.drain(..).map(|text| (text, false)));
    let index = if pool.is_empty() {
        0
    } else {
        (card.id.unsigned_abs() as usize) % pool.len()
    };
    let correct_item = pool.remove(0);
    pool.insert(index, correct_item);
    for (text, correct) in pool {
        choices.push(ChoiceView { text, correct });
    }
    choices
}

/// Shows the next due/learning review card.
pub async fn review_page(
    State(state): State<AppState>,
    Query(query): Query<ReviewQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let queue = ReviewQueue::parse(query.queue.as_deref());
    let mode = ReviewMode::parse(query.mode.as_deref());
    let show_sentences = query.show_sentences.is_some();
    let sort = LearningSort::parse(query.sort.as_deref());
    let descending = query.dir.as_deref() == Some("desc");
    let now = crate::services::srs::now_utc();
    let loaded = with_conn_lang(&state, lang, move |conn| {
        if queue == ReviewQueue::AllLearning {
            let learning_cards = all_learning_cards(conn, now, sort, descending)?;
            let counts = review_counts(conn, now)?;
            return Ok((None, learning_cards, counts, [1, 1, 1, 1], Vec::new(), Vec::new()));
        }
        let card = next_card(conn, queue, now)?;
        let counts = review_counts(conn, now)?;
        let previews = match &card {
            Some(card) => preview_intervals(conn, card.id, now)?,
            None => [1, 1, 1, 1],
        };
        let choices = match &card {
            Some(card) if mode == ReviewMode::Choice && !card.meaning.trim().is_empty() => {
                let distractors = distractor_meanings(conn, card.term_id, &card.meaning, 3)?;
                shuffle_choices(card, card.meaning.clone(), distractors)
            }
            _ => Vec::new(),
        };
        let sentences = match (&card, show_sentences) {
            (Some(card), true) => sentence_hits(conn, card.term_id, REVIEW_SENTENCE_LIMIT)?,
            _ => Vec::new(),
        };
        Ok((
            card,
            Vec::new(),
            counts,
            previews,
            choices,
            sentences,
        ))
    })
    .await?;
    let (card, learning_cards, counts, previews, choices, sentences) = loaded;
    let notice = if query.enrolled.is_some() {
        Some(
            lang.pick(
                "Word added to Review and marked Learning.",
                "Wort wurde zum Wiederholen hinzugefügt und als lernend markiert.",
            )
            .to_string(),
        )
    } else if query.graded.is_some() {
        let days = query
            .days
            .as_deref()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(1);
        Some(match lang {
            Lang::En => format!(
                "Card scheduled again in {days} {}.",
                if days == 1 { "day" } else { "days" }
            ),
            Lang::De => format!(
                "Karte für in {days} {} erneut geplant.",
                if days == 1 { "Tag" } else { "Tagen" }
            ),
        })
    } else {
        None
    };
    render(
        LabReviewTemplate {
            card,
            learning_cards,
            counts,
            queue_value: queue.key().to_string(),
            mode_value: mode.key().to_string(),
            sort_value: sort.key().to_string(),
            sort_descending: descending,
            notice,
            again_days: previews[0],
            hard_days: previews[1],
            good_days: previews[2],
            easy_days: previews[3],
            sentences,
            show_sentences,
            choices,
            lang,
            active_tool: "review".to_string(),
        },
        lang,
    )
    .await
}

/// Renders the top book sentences for one family card (HTMX partial).
pub async fn review_sentences(
    State(state): State<AppState>,
    Query(query): Query<SentencesQuery>,
) -> Result<Html<String>, AppError> {
    let lang = state.lang();
    let term_id = query.term_id;
    let sentences = with_conn_lang(&state, lang, move |conn| {
        sentence_hits(conn, term_id, REVIEW_SENTENCE_LIMIT)
    })
    .await?;
    render(ReviewSentencesTemplate { sentences, lang }, lang).await
}

/// Grades one card and removes it from the due queue until its next due date.
pub async fn grade(
    State(state): State<AppState>,
    Form(form): Form<GradeForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let Some(rating) = ReviewRating::from_i32(form.rating) else {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Invalid review rating.", "Ungültige Bewertung."),
        ));
    };
    let queue = ReviewQueue::parse(Some(form.queue.as_str()));
    let mode = ReviewMode::parse(Some(form.mode.as_str()));
    let now = crate::services::srs::now_utc();
    let card_id = form.card_id;
    let outcome = with_conn_lang(&state, lang, move |conn| {
        grade_card(conn, card_id, rating, now)
    })
    .await?;
    Ok(Redirect::to(&format!(
        "/lab/review?queue={}&mode={}&graded={}&days={}",
        queue.key(),
        mode.key(),
        rating.key(),
        outcome.scheduled_days
    )))
}

/// Suspends a card so it disappears from the review queue without losing history.
pub async fn suspend(
    State(state): State<AppState>,
    Form(form): Form<SuspendForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let queue = ReviewQueue::parse(Some(form.queue.as_str()));
    let mode = ReviewMode::parse(Some(form.mode.as_str()));
    let now = crate::services::srs::now_utc();
    let card_id = form.card_id;
    let suspended = form.suspended != 0;
    with_conn_lang(&state, lang, move |conn| {
        set_suspended(conn, card_id, suspended, now)?;
        Ok(())
    })
    .await?;
    Ok(Redirect::to(&format!(
        "/lab/review?queue={}&mode={}",
        queue.key(),
        mode.key()
    )))
}

/// Deletes a card from SRS without changing the word's vocabulary status.
pub async fn delete(
    State(state): State<AppState>,
    Form(form): Form<DeleteForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    let now = crate::services::srs::now_utc();
    let card_id = form.card_id;
    with_conn_lang(&state, lang, move |conn| {
        delete_card(conn, card_id, now)?;
        Ok(())
    })
    .await?;
    let sort = LearningSort::parse(Some(form.sort.as_str()));
    let target = if form.sort.is_empty() {
        "/lab/review?queue=all".to_string()
    } else {
        let dir = if form.dir == "desc" { "desc" } else { "asc" };
        format!("/lab/review?queue=all&sort={}&dir={dir}", sort.key())
    };
    Ok(Redirect::to(&target))
}

/// Adds a word from the Study List to the Review queue (marks it Learning).
pub async fn enroll(
    State(state): State<AppState>,
    Form(form): Form<EnrollForm>,
) -> Result<Redirect, AppError> {
    let lang = state.lang();
    if form.key.trim().is_empty() {
        return Err(AppError::bad_request(
            lang,
            lang.pick("Missing word.", "Wort fehlt."),
        ));
    }
    let key = form.key;
    let text = form.text;
    let now = crate::services::srs::now_utc();
    with_conn_lang(&state, lang, move |conn| {
        enroll_term(conn, &key, &text, now)?;
        Ok(())
    })
    .await?;
    Ok(Redirect::to("/lab/review?enrolled=1"))
}
