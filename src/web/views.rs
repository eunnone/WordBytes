//! Askama view templates and their view-model helpers. Handlers build
//! plain data (from services/repos) and hand it to these templates; the
//! sorting helpers for the library list also live here because they only
//! order already-loaded view rows.

use std::cmp::Ordering;

use askama::Template;

use crate::i18n::Lang;
use crate::repo::{TextDifficulty, TextSummary, TextWordStats};
use crate::services::{
    CompoundPartView, ImportSummary, PlayerCueView, QuickLookupView, ReaderPage, SubtitleCue,
    TermPanelView,
};
use crate::shortcuts::Shortcuts;
use crate::web::handlers::library::LibraryRow;
use crate::web::handlers::vocabulary::{FilterChoice, StatusChoice, VocabularyRow};

#[derive(Template)]
#[template(path = "reader.html")]
pub(crate) struct ReaderTemplate {
    pub(crate) page: ReaderPage,
    pub(crate) prev_url: String,
    pub(crate) has_prev: bool,
    pub(crate) next_url: String,
    pub(crate) has_next: bool,
    pub(crate) prev_chapter_url: String,
    pub(crate) has_prev_chapter: bool,
    pub(crate) next_chapter_url: String,
    pub(crate) has_next_chapter: bool,
    pub(crate) show_chapter_heading: bool,
    pub(crate) include_footer: bool,
    pub(crate) show_page_nav: bool,
    pub(crate) peek: bool,
    pub(crate) lang: Lang,
    pub(crate) shortcuts: Shortcuts,
    pub(crate) hover_meaning: bool,
}

#[derive(Template)]
#[template(path = "partials/reader_page.html")]
pub(crate) struct ReaderPageSectionTemplate {
    pub(crate) page: ReaderPage,
    pub(crate) prev_url: String,
    pub(crate) has_prev: bool,
    pub(crate) next_url: String,
    pub(crate) has_next: bool,
    pub(crate) prev_chapter_url: String,
    pub(crate) has_prev_chapter: bool,
    pub(crate) next_chapter_url: String,
    pub(crate) has_next_chapter: bool,
    pub(crate) show_chapter_heading: bool,
    pub(crate) include_footer: bool,
    pub(crate) show_page_nav: bool,
    pub(crate) lang: Lang,
    pub(crate) hover_meaning: bool,
}

#[derive(Template)]
#[template(path = "page_edit.html")]
pub(crate) struct PageEditTemplate {
    pub(crate) text_id: i64,
    pub(crate) title: String,
    pub(crate) page_number: i64,
    pub(crate) page_count: i64,
    pub(crate) content: String,
    pub(crate) lang: Lang,
}

#[derive(Template)]
#[template(path = "player.html")]
pub(crate) struct PlayerTemplate {
    pub(crate) lang: Lang,
    pub(crate) shortcuts: Shortcuts,
}

#[derive(Template)]
#[template(path = "partials/player_cues.html")]
pub(crate) struct PlayerCuesTemplate {
    pub(crate) cues: Vec<PlayerCueView>,
    pub(crate) hover_meaning: bool,
}

#[derive(Template)]
#[template(path = "partials/player_translation_cues.html")]
pub(crate) struct PlayerTranslationCuesTemplate {
    pub(crate) cues: Vec<SubtitleCue>,
}

#[derive(Template)]
#[template(path = "partials/term_panel.html")]
pub(crate) struct TermPanelTemplate {
    pub(crate) panel: TermPanelView,
    pub(crate) lang: Lang,
}

#[derive(Template)]
#[template(path = "partials/quick_lookup.html")]
pub(crate) struct QuickLookupTemplate {
    pub(crate) lookup: QuickLookupView,
    pub(crate) lang: Lang,
}

#[derive(Template)]
#[template(path = "partials/compound_hover.html")]
pub(crate) struct CompoundHoverTemplate {
    pub(crate) parts: Vec<CompoundPartView>,
}

/// Display form of a CEFR half level, such as `B1.2`.
pub(crate) fn difficulty_label(level: crate::domain::DifficultyLevel) -> &'static str {
    use crate::domain::DifficultyLevel::*;
    match level {
        A1Low => "A1.1",
        A1High => "A1.2",
        A2Low => "A2.1",
        A2High => "A2.2",
        B1Low => "B1.1",
        B1High => "B1.2",
        B2Low => "B2.1",
        B2High => "B2.2",
        C1Low => "C1.1",
        C1High => "C1.2",
        C2Low => "C2.1",
        C2High => "C2.2",
    }
}

/// CSS class for color grouping by CEFR band.
pub(crate) fn difficulty_css_class(level: crate::domain::DifficultyLevel) -> &'static str {
    use crate::domain::DifficultyLevel::*;
    match level {
        A1Low | A1High | A2Low | A2High => "level-a",
        B1Low | B1High | B2Low | B2High => "level-b",
        C1Low | C1High | C2Low | C2High => "level-c",
    }
}

/// Sortable columns of the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibrarySort {
    Title,
    Words,
    Level,
    Status,
    LastRead,
}

impl LibrarySort {
    pub(crate) const ALL: [LibrarySort; 5] = [
        LibrarySort::Title,
        LibrarySort::Words,
        LibrarySort::Level,
        LibrarySort::Status,
        LibrarySort::LastRead,
    ];

    pub(crate) fn parse(raw: Option<&str>, default: Self) -> Self {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("title") | Some("titel") => LibrarySort::Title,
            Some("words") | Some("word_count") | Some("wörter") | Some("woerter") => {
                LibrarySort::Words
            }
            Some("level") | Some("niveau") | Some("difficulty") => LibrarySort::Level,
            Some("status") | Some("statuses") => LibrarySort::Status,
            Some("last_read") | Some("lastread") | Some("recent") | Some("zuletzt") => {
                LibrarySort::LastRead
            }
            _ => default,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            LibrarySort::Title => "title",
            LibrarySort::Words => "words",
            LibrarySort::Level => "level",
            LibrarySort::Status => "status",
            LibrarySort::LastRead => "last_read",
        }
    }

    pub(crate) fn default_dir(self) -> SortDir {
        match self {
            LibrarySort::Title | LibrarySort::Level => SortDir::Asc,
            LibrarySort::Words | LibrarySort::Status | LibrarySort::LastRead => SortDir::Desc,
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            LibrarySort::Title => lang.pick("Title", "Titel"),
            LibrarySort::Words => lang.pick("Word count", "Wörter"),
            LibrarySort::Level => lang.pick("Level", "Niveau"),
            LibrarySort::Status => lang.pick("Statuses", "Status"),
            LibrarySort::LastRead => lang.pick("Last read", "Zuletzt gelesen"),
        }
    }

    pub(crate) fn description(self, lang: Lang) -> &'static str {
        match self {
            LibrarySort::Title => lang.pick("Sort alphabetically", "Alphabetisch sortieren"),
            LibrarySort::Words => lang.pick("Sort by word count", "Nach Wortzahl sortieren"),
            LibrarySort::Level => lang.pick(
                "Sort by estimated vocabulary level",
                "Nach geschätztem Vokabelniveau sortieren",
            ),
            LibrarySort::Status => lang.pick(
                "Sort by share of known words",
                "Nach Anteil bekannter Wörter sortieren",
            ),
            LibrarySort::LastRead => lang.pick("Sort by last read time", "Nach Lesezeit sortieren"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SortDir {
    Asc,
    Desc,
}

impl SortDir {
    pub(crate) fn parse(raw: Option<&str>) -> Option<Self> {
        match raw.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
            Some("asc") | Some("ascending") | Some("aufsteigend") => Some(SortDir::Asc),
            Some("desc") | Some("descending") | Some("absteigend") => Some(SortDir::Desc),
            _ => None,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            SortDir::Asc => "asc",
            SortDir::Desc => "desc",
        }
    }

    pub(crate) fn toggle(self) -> Self {
        match self {
            SortDir::Asc => SortDir::Desc,
            SortDir::Desc => SortDir::Asc,
        }
    }

    pub(crate) fn aria(self) -> &'static str {
        match self {
            SortDir::Asc => "ascending",
            SortDir::Desc => "descending",
        }
    }

    pub(crate) fn indicator(self) -> &'static str {
        match self {
            SortDir::Asc => "▲",
            SortDir::Desc => "▼",
        }
    }
}

pub(crate) struct SortHeader {
    pub(crate) label: &'static str,
    pub(crate) class: &'static str,
    pub(crate) url: String,
    pub(crate) active: bool,
    pub(crate) aria_sort: &'static str,
    pub(crate) indicator: &'static str,
    pub(crate) tooltip: String,
}

pub(crate) struct LibraryEntry {
    pub(crate) summary: TextSummary,
    pub(crate) stats: Option<TextWordStats>,
    pub(crate) difficulty: Option<TextDifficulty>,
}

#[derive(Template)]
#[template(path = "library.html")]
pub(crate) struct LibraryTemplate {
    pub(crate) texts: Vec<LibraryRow>,
    pub(crate) headers: Vec<SortHeader>,
    pub(crate) hero: Option<LibraryRow>,
    pub(crate) search_query: String,
    pub(crate) lang: Lang,
}

#[derive(Template)]
#[template(path = "import_text.html")]
pub(crate) struct ImportTemplate {
    pub(crate) title: String,
    pub(crate) content: String,
    pub(crate) target_words: String,
    pub(crate) lemmatize: bool,
    pub(crate) large_model_available: bool,
    pub(crate) model_dialog_open: bool,
    pub(crate) has_error: bool,
    pub(crate) error: String,
    pub(crate) lang: Lang,
}

impl ImportTemplate {
    pub(crate) fn new(
        title: &str,
        content: &str,
        target_words: &str,
        lemmatize: bool,
        error: Option<&str>,
        lang: Lang,
    ) -> Self {
        Self {
            title: title.to_string(),
            content: content.to_string(),
            target_words: target_words.to_string(),
            lemmatize,
            large_model_available: false,
            model_dialog_open: false,
            has_error: error.is_some(),
            error: error.unwrap_or_default().to_string(),
            lang,
        }
    }

    pub(crate) fn with_model_dialog(
        mut self,
        large_model_available: bool,
        model_dialog_open: bool,
    ) -> Self {
        self.large_model_available = large_model_available;
        self.model_dialog_open = large_model_available && model_dialog_open;
        self
    }
}

#[derive(Template)]
#[template(path = "import_summary.html")]
pub(crate) struct ImportSummaryTemplate {
    pub(crate) title: String,
    pub(crate) pages: i64,
    pub(crate) words: i64,
    pub(crate) chapters: i64,
    pub(crate) text_id: i64,
    pub(crate) lemmatization_notice: Option<String>,
    pub(crate) lemmatization_warning: Option<String>,
    pub(crate) lang: Lang,
}

impl ImportSummaryTemplate {
    pub(crate) fn new(title: String, summary: ImportSummary, lang: Lang) -> Self {
        Self {
            title,
            pages: summary.pages,
            words: summary.words,
            chapters: summary.chapters,
            text_id: summary.text_id,
            lemmatization_notice: None,
            lemmatization_warning: None,
            lang,
        }
    }

    pub(crate) fn with_lemmatization(
        mut self,
        notice: Option<String>,
        warning: Option<String>,
    ) -> Self {
        self.lemmatization_notice = notice;
        self.lemmatization_warning = warning;
        self
    }
}

pub(crate) fn sort_headers(
    lang: Lang,
    sort: LibrarySort,
    dir: SortDir,
    search_query: &str,
) -> Vec<SortHeader> {
    LibrarySort::ALL
        .into_iter()
        .map(|column| {
            let active = column == sort;
            let next_dir = if active {
                dir.toggle()
            } else {
                column.default_dir()
            };
            let tooltip = match (lang, next_dir) {
                (Lang::En, SortDir::Asc) => "ascending".to_string(),
                (Lang::En, SortDir::Desc) => "descending".to_string(),
                (Lang::De, SortDir::Asc) => "aufsteigend".to_string(),
                (Lang::De, SortDir::Desc) => "absteigend".to_string(),
            };
            SortHeader {
                label: column.label(lang),
                class: if column == LibrarySort::Words {
                    "library-number-header"
                } else {
                    ""
                },
                url: {
                    let mut url = format!("/?sort={}&dir={}", column.key(), next_dir.key());
                    if !search_query.is_empty() {
                        url.push_str(&format!("&q={}", encode_query_value(search_query)));
                    }
                    url
                },
                active,
                aria_sort: if active { dir.aria() } else { "none" },
                indicator: if active { dir.indicator() } else { "" },
                tooltip: format!("{} ({tooltip})", column.description(lang)),
            }
        })
        .collect()
}

/// Percent-encodes a value for use as a single query parameter.
fn encode_query_value(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

pub(crate) fn sort_entries(entries: &mut [LibraryEntry], sort: LibrarySort, dir: SortDir) {
    entries.sort_by(|left, right| {
        let ordering = match sort {
            LibrarySort::Title => {
                let left_title = left.summary.title.to_lowercase();
                let right_title = right.summary.title.to_lowercase();
                apply_dir(left_title.cmp(&right_title), dir)
            }
            LibrarySort::Words => apply_dir(
                left.summary.total_words.cmp(&right.summary.total_words),
                dir,
            ),
            LibrarySort::Level => compare_optional(
                left.difficulty.as_ref().and_then(|entry| entry.p90_rank),
                right.difficulty.as_ref().and_then(|entry| entry.p90_rank),
                dir,
            ),
            LibrarySort::Status => compare_status(left.stats.as_ref(), right.stats.as_ref(), dir),
            LibrarySort::LastRead => {
                let left_read = left
                    .summary
                    .last_read_at
                    .as_deref()
                    .unwrap_or(&left.summary.created_at);
                let right_read = right
                    .summary
                    .last_read_at
                    .as_deref()
                    .unwrap_or(&right.summary.created_at);
                apply_dir(left_read.cmp(right_read), dir)
            }
        };
        ordering.then_with(|| left.summary.id.cmp(&right.summary.id))
    });
}

fn apply_dir(ordering: Ordering, dir: SortDir) -> Ordering {
    match dir {
        SortDir::Asc => ordering,
        SortDir::Desc => ordering.reverse(),
    }
}

/// Optional values always sort to the end regardless of direction.
fn compare_optional<T: Ord>(left: Option<T>, right: Option<T>, dir: SortDir) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => apply_dir(left.cmp(&right), dir),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare_status(
    left: Option<&TextWordStats>,
    right: Option<&TextWordStats>,
    dir: SortDir,
) -> Ordering {
    let share = |stats: Option<&TextWordStats>| {
        stats.and_then(|stats| {
            let counted = stats.counted_words();
            (counted > 0).then_some(stats.known as f64 / counted as f64)
        })
    };
    let left_share = share(left);
    let right_share = share(right);
    match (left_share, right_share) {
        (Some(left_share), Some(right_share)) => apply_dir(
            left_share
                .partial_cmp(&right_share)
                .unwrap_or(Ordering::Equal),
            dir,
        ),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[derive(Template)]
#[template(path = "vocabulary.html")]
pub(crate) struct VocabularyTemplate {
    pub(crate) q: String,
    pub(crate) kind_value: String,
    pub(crate) base_value: String,
    pub(crate) per_page_value: String,
    pub(crate) all_url: String,
    pub(crate) base_url: String,
    pub(crate) form_url: String,
    pub(crate) export_url: String,
    pub(crate) status_options: Vec<FilterChoice>,
    pub(crate) pos_options: Vec<FilterChoice>,
    pub(crate) cleaned_message: Option<String>,
    /// Pre-rendered results/OOB partial so full and HTMX responses share one template.
    pub(crate) results_html: String,
    pub(crate) lang: Lang,
    pub(crate) shortcuts: Shortcuts,
}

#[derive(Template)]
#[template(path = "partials/vocabulary_oob.html")]
pub(crate) struct VocabularyResultsTemplate {
    pub(crate) q: String,
    pub(crate) status_value: String,
    pub(crate) pos_value: String,
    pub(crate) sort_value: String,
    pub(crate) sort_dir: String,
    pub(crate) word_sort_url: String,
    pub(crate) pos_sort_url: String,
    pub(crate) meaning_sort_url: String,
    pub(crate) status_sort_url: String,
    pub(crate) frequency_sort_url: String,
    pub(crate) status_choices: Vec<StatusChoice>,
    pub(crate) rows: Vec<VocabularyRow>,
    pub(crate) total: i64,
    pub(crate) page: i64,
    pub(crate) total_pages: i64,
    pub(crate) has_prev: bool,
    pub(crate) has_next: bool,
    pub(crate) prev_url: String,
    pub(crate) next_url: String,
    pub(crate) range_start: String,
    pub(crate) range_end: String,
    pub(crate) total_display: String,
    pub(crate) per_page_value: String,
    pub(crate) export_url: String,
    pub(crate) cleanup_count: i64,
    pub(crate) lang: Lang,
    pub(crate) kind_value: String,
    pub(crate) all_url: String,
    pub(crate) base_url: String,
    pub(crate) form_url: String,
    pub(crate) base_value: String,
    /// True only for HTMX responses, where the nav tabs and export link are
    /// out-of-band replacements instead of inline content.
    pub(crate) is_oob: bool,
}

#[derive(Template)]
#[template(path = "vocabulary_new.html")]
pub(crate) struct NewTermTemplate {
    pub(crate) text: String,
    pub(crate) meaning: String,
    pub(crate) example_sentence: String,
    pub(crate) frequency_rank: String,
    pub(crate) parent: String,
    pub(crate) pos_options: Vec<FilterChoice>,
    pub(crate) status_choices: Vec<StatusChoice>,
    pub(crate) has_error: bool,
    pub(crate) error: String,
    pub(crate) lang: Lang,
}
