//! Service layer: splits and imports texts.

/// Errors returned by service-layer operations. Database, linking,
/// lemmatizer, and EPUB failures keep their types; everything else
/// (context messages from `anyhow`-style call sites) lands in `Anyhow`.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    #[error(transparent)]
    Db(#[from] crate::db::DbError),
    #[error(transparent)]
    Link(#[from] families::LinkError),
    #[error(transparent)]
    Lemmatize(#[from] LemmatizerError),
    #[error("{0:#}")]
    Anyhow(#[from] anyhow::Error),
}

/// Result type of service-layer operations that have migrated to typed
/// errors (lemmatize orchestration and text import). Other services still
/// return `anyhow::Result` and convert via `?`.
pub type ServiceResult<T> = std::result::Result<T, ServiceError>;

// Direct rusqlite failures (transactions, raw prepares in services) fold
// into the database variant instead of forcing a `DbError` hop at each site.
impl From<rusqlite::Error> for ServiceError {
    fn from(error: rusqlite::Error) -> Self {
        ServiceError::Db(error.into())
    }
}

pub mod analyze;
pub mod anki;
pub mod backup;
pub mod compounds;
pub mod csv_io;
pub mod dictionary;
pub mod difficulty;
pub mod epub;
pub mod families;
pub mod frequency;
pub mod lemmas;

pub use lemmas::{Lemmatizer, LemmatizerError, SpaCyLemmatizer};
pub mod library_stats;
pub mod matroska;
pub mod onboarding;
pub mod panel;
pub mod player;
pub(crate) mod row_view;
pub mod pos;
pub mod quick_lookup;
pub mod reader;
pub mod senses;
pub mod sentences;
pub mod separable_verbs;
pub mod srs;
pub mod stats_charts;
pub mod status;
pub mod study_list;
pub mod subtitles;
pub mod text_formats;
pub mod text_import;
pub mod text_stats;
pub mod translate;

pub use analyze::{
    analyze_book, display_forms, AnalyzeBook, AnalyzeSort, AnalyzeSortSpec, AnalyzeStatus,
    AnalyzeWord, MinCount, NameFilter, ANALYZE_LIMIT,
};
pub use anki::{anki_rows, export_anki_bytes, AnkiExportParams, AnkiFormat, AnkiRow};
pub use compounds::compound_hint;
pub use csv_io::{
    export_csv, import_csv, import_csv_with_lang, preview_csv, preview_csv_with_lang, CsvPreview,
    SampleRow,
};
pub use difficulty::{
    calculate_all_difficulties, calculate_difficulties_for_ids, calculate_text_difficulty,
    ensure_all_difficulties,
};
pub use epub::{is_epub, parse_epub, EpubBook, EpubChapter};
pub use frequency::{
    frequency_words, mark_known, preview_mark_known, FrequencyList, FrequencyWord,
    MarkKnownPreview, MarkKnownResult, MarkKnownScope, FREQUENCY_BLOCK_COUNT,
    FREQUENCY_GROUP_SIZE, FREQUENCY_WORD_LIMIT,
};
pub use panel::{
    article_for_gender, build_panel, compound_hover_hint, panel_view, CompoundPartView,
    PanelTarget, TermPanelView,
};
pub use player::{build_player_cues, PlayerCueView};
pub use pos::sync_term_positions;
pub use quick_lookup::{quick_lookup, QuickLookupView};
pub use reader::{
    complete_page_if_due, implicit_read_due, load_reader_page, mark_page_read,
    mark_page_unknowns_known, record_page_view, ChapterView, ReaderPage, WordSpan,
};
pub use separable_verbs::{separable_verb_hint, SeparableHint};
pub use sentences::{
    sentence_hits, sentence_quality_score, SentenceHit, REVIEW_SENTENCE_LIMIT,
};
pub use srs::{
    all_learning_cards, delete_card, distractor_meanings, enroll_term, grade_card, next_card,
    preview_intervals, review_counts, set_suspended, sync_learning_cards, GradeOutcome,
    LearningSort, ReviewCard, ReviewCounts, ReviewMode, ReviewQueue, ReviewRating,
    DESIRED_RETENTION,
};
pub use status::set_status_for_keys;
pub use study_list::{
    study_list, StudyListParams, StudyListResult, StudyListRow, StudySort, StudyStatusFilter,
    STUDY_LIST_DEFAULT_MIN_HITS, STUDY_LIST_LIMIT,
};
pub use subtitles::{parse_subtitles, ParsedSubtitles, SubtitleCue};
pub use text_import::{
    ensure_token_counts, import_epub, import_parsed, import_text, split_into_pages,
    update_page_text, ImportSummary, PageDraft,
};
pub use text_stats::{calculate_all_text_stats, calculate_text_stats, refresh_stored_text_stats};
pub use library_stats::{
    dirty_rows, mark_all_texts_dirty, mark_families_dirty, mark_family_dirty,
    mark_text_dirty, mark_texts_dirty, mark_texts_for_keys, process_dirty_row,
    process_dirty_rows, DirtyText,
};
pub use matroska::{
    extract_mkv_subtitles, probe_mkv_tracks, MkvError, MkvExtraction, MkvProbe, MkvTrackInfo,
    MkvUnsupportedReason,
};
pub use translate::sentence_translate_url;
