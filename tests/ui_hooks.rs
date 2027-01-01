//! Guardrails for the UI contract between templates, JavaScript and CSS.
//!
//! Templates/JS/CSS are embedded in the binary; these assertions pin the hooks
//! that the scripts and regression tests rely on. Update them in the same
//! change that intentionally renames a hook.

#[test]
fn pages_do_not_duplicate_nav_with_back_buttons() {
    // The main nav (and, on Lab pages, the Lab pills) already lead back;
    // header "Back to …" buttons that duplicate them were removed. Analyze
    // is reached from the Library, so it has no back button at all — neither
    // to the library nor to the reader. Cancel on Page edit stays: that page
    // is entered from the reader footer and Cancel returns there.
    for (file, template) in [
        ("study_list.html", include_str!("../templates/study_list.html")),
        ("lab_anki.html", include_str!("../templates/lab_anki.html")),
        ("lab_review.html", include_str!("../templates/lab_review.html")),
        (
            "csv_import.html",
            include_str!("../templates/csv_import.html"),
        ),
        (
            "import_text.html",
            include_str!("../templates/import_text.html"),
        ),
        (
            "vocabulary_new.html",
            include_str!("../templates/vocabulary_new.html"),
        ),
        (
            "page_edit.html",
            include_str!("../templates/page_edit.html"),
        ),
    ] {
        assert!(
            !template.contains("Back to"),
            "{file} must not render a redundant Back button"
        );
    }
    // Import summary keeps its bottom action row (Open reader + library) but
    // not the duplicate header button.
    let summary = include_str!("../templates/import_summary.html");
    assert_eq!(summary.matches("Back to library").count(), 1);
}

#[test]
fn stylesheet_keeps_shared_selectors() {
    // app.css is served as the concatenation of its banner-section parts
    // (see static/css_parts/README.md); mirror that assembly here.
    let css = concat!(
        include_str!("../static/css_parts/01-header.css"),
        include_str!("../static/css_parts/02-design-tokens.css"),
        include_str!("../static/css_parts/03-states-responsive-adjustments.css"),
        include_str!("../static/css_parts/04-fonts-self-hosted.css"),
        include_str!("../static/css_parts/05-shared-primitives-used.css"),
        include_str!("../static/css_parts/06-reader-calm-reading.css"),
        include_str!("../static/css_parts/07-library-quiet-list.css"),
        include_str!("../static/css_parts/08-vocabulary-and-analyze.css"),
        include_str!("../static/css_parts/09-settings-flat-rows.css"),
        include_str!("../static/css_parts/10-statistics-flat-summary.css"),
        include_str!("../static/css_parts/11-forms-and-remaining.css"),
        include_str!("../static/css_parts/12-lab-experimental-study.css"),
        include_str!("../static/css_parts/13-responsive-print-and.css"),
        include_str!("../static/css_parts/14-narrow-screens-final.css"),
        include_str!("../static/css_parts/15-player-session-only.css"),
    );
    for selector in [
        ".word",
        ".status-unknown",
        ".status-learning",
        ".status-known",
        ".status-ignored",
        "#term-panel",
        ".panel-layout",
        ".reader-toolbar",
        ".reader-footer",
        ".reader-display-panel",
        ".term-delete-form",
        ".status-option",
        ".quick-lookup",
        ".help-panel",
        ".undo-toast",
        ".row-menu",
        ".delete-confirm",
        ".base-suggestions",
        ".base-suggestion",
        ".player-subtitle-stack",
        ".player-transcript",
        ".player-toolbar",
        ".player-pill",
        ".player-breakdown",
        ".player-focus-exit",
        ".player-focus-mode",
        ".player-focus-panel-close",
        ".player-mkv-panel",
        ".player-mkv-selects",
        ".player-mkv-field",
        ".player-mkv-apply",
        ".player-mkv-status",
    ] {
        assert!(
            css.contains(selector),
            "missing selector in app.css: {selector}"
        );
    }
}

#[test]
fn reader_template_keeps_toolbar_panel_and_footer_hooks() {
    let reader = include_str!("../templates/reader.html");
    let page = include_str!("../templates/partials/reader_page.html");
    let footer = include_str!("../templates/partials/reader_footer.html");
    let all = format!("{reader}\n{page}\n{footer}");
    for hook in [
        "class=\"reader-toolbar\"",
        "class=\"reader-footer\"",
        "class=\"reader-display\"",
        "data-reader-font-family",
        "data-reader-font-step=\"-5\"",
        "data-reader-font-step=\"5\"",
        "data-reader-font-input",
        "data-reader-leading",
        "data-reader-width",
        "data-reader-mode-select",
        "data-reader-dark",
        "data-reader-focus-toggle",
        "data-chapters-toggle",
        "data-chapters-close",
        "data-chapter-link",
        "data-read-aloud",
        "data-read-aloud-label",
        "data-page-jump",
        "data-page-jump-trigger",
        "data-page-jump-form",
        "data-page-jump-input",
        "data-reader-stream",
        "data-reader-page",
        "data-reader-load-status",
        "data-reader-inline-read",
        "id=\"prev-page\"",
        "id=\"next-page\"",
        "class=\"mark-read-form\"",
        "id=\"term-panel\"",
    ] {
        assert!(
            all.contains(hook),
            "missing reader hook in reader/page/footer templates: {hook}"
        );
    }
    let paragraphs = include_str!("../templates/partials/reader_paragraphs.html");
    assert!(
        paragraphs.contains("partials/word_span.html"),
        "reader_paragraphs.html must use the shared word span partial"
    );
    let word_span = include_str!("../templates/partials/word_span.html");
    assert!(
        word_span.contains("hx-target=\"#term-panel\""),
        "missing term panel target in word_span.html"
    );
    assert!(!reader.contains("fonts.googleapis"));
    assert!(!reader.contains("fonts.gstatic"));
}

#[test]
fn term_panel_keeps_form_and_delete_hooks() {
    let panel = include_str!("../templates/partials/term_panel.html");
    for hook in [
        "partials/panel_context.html",
        "id=\"panel-hints\"",
        "id=\"term-form\"",
        "id=\"term-status\"",
        "data-status-remote",
        "data-pronounce=",
        "term-delete-button",
        "data-delete-form",
        "data-delete-start",
        "data-delete-cancel",
        "class=\"status-option",
        "data-base-suggest",
        "data-term-edit-toggle",
        "data-term-word-edit",
        "data-term-save",
    ] {
        assert!(
            panel.contains(hook),
            "missing hook in term_panel.html: {hook}"
        );
    }
    assert!(
        !panel.contains("<svg"),
        "panel should use icon partials, not inline svg"
    );
    let context = include_str!("../templates/partials/panel_context.html");
    for field in [
        "name=\"context\"",
        "name=\"text_id\"",
        "name=\"sentence\"",
        "name=\"sentence_index\"",
    ] {
        assert!(context.contains(field), "missing hidden field: {field}");
    }
}

#[test]
fn page_templates_keep_their_javascript_hooks() {
    let library = include_str!("../templates/library.html");
    for hook in [
        "site-search-input",
        "library-search",
        "class=\"row-menu\"",
        "data-rename-trigger",
        "data-delete-form",
        "data-delete-start",
        "data-delete-cancel",
        "library-table",
    ] {
        assert!(
            library.contains(hook),
            "missing hook in library.html: {hook}"
        );
    }

    let vocabulary = include_str!("../templates/vocabulary.html");
    for hook in [
        "data-vocabulary-filters",
        "id=\"vocabulary-results\"",
        "class=\"vocab-tabs\"",
    ] {
        assert!(
            vocabulary.contains(hook),
            "missing hook in vocabulary.html: {hook}"
        );
    }
    let results = include_str!("../templates/partials/vocabulary_results.html");
    assert!(results.contains("data-confirm-bulk"));
    assert!(results.contains("data-confirm-cleanup"));
    let oob = include_str!("../templates/partials/vocabulary_oob.html");
    assert!(oob.contains("id=\"export-link\""));
    assert!(oob.contains("id=\"vocab-tabs\""));

    let analyze = include_str!("../templates/study_list.html");
    for hook in [
        "id=\"analyze-filters\"",
        "id=\"analyze-results\"",
        "id=\"term-panel\"",
    ] {
        assert!(
            analyze.contains(hook),
            "missing hook in study_list.html (book scope): {hook}"
        );
    }
    let analyze_results = include_str!("../templates/partials/analyze_results.html");
    for hook in ["id=\"analyze-bulk\"", "data-analyze-select-all"] {
        assert!(
            analyze_results.contains(hook),
            "missing hook in analyze_results.html: {hook}"
        );
    }

    let settings = include_str!("../templates/settings.html");
    for hook in [
        "data-instant-language",
        "data-theme-choice",
        "data-instant-hover-meaning",
        "data-hover-meaning-toggle",
        "data-instant-stretch",
        "data-instant-shortcuts",
        "data-key-capture",
        "data-modifier-capture",
        "data-modifier-value",
        "data-scan-form",
        "data-scan-button",
        "data-scan-label-default",
        "data-scan-label-busy",
        "id=\"scan-status\"",
        "data-model-dialog",
        "data-model-input",
        "data-model-choice",
    ] {
        assert!(
            settings.contains(hook),
            "missing hook in settings.html: {hook}"
        );
    }

    let lab_review = include_str!("../templates/lab_review.html");
    for hook in [
        "data-review-card",
        "data-review-reveal",
        "data-review-grade",
        "data-review-choice",
        "data-review-sentences-button",
        "data-review-learning-list",
        "review-delete-button",
    ] {
        assert!(
            lab_review.contains(hook),
            "missing hook in lab_review.html: {hook}"
        );
    }

    let vocab_frequency = include_str!("../templates/vocabulary_frequency.html");
    for hook in [
        "data-frequency-list",
        "data-frequency-group",
        "data-frequency-word",
        "data-frequency-search",
        "data-status-filter",
        "data-frequency-levels",
        "data-mark-preset",
        "data-mark-block",
        "data-frequency-confirm-template",
    ] {
        assert!(
            vocab_frequency.contains(hook),
            "missing hook in vocabulary_frequency.html: {hook}"
        );
    }

    let player = include_str!("../templates/player.html");
    for hook in [
        "data-player-media-input",
        "data-player-subtitle-input",
        "data-player-translation-input",
        "data-player-toggle-primary",
        "data-player-toggle-translation",
        "data-player-toggle-transcript",
        "data-player-toggle-focus",
        "data-player-focus-exit",
        "data-player-toolbar",
        "data-player-mkv-panel",
        "data-player-mkv-primary",
        "data-player-mkv-translation",
        "data-player-mkv-apply",
        "data-player-mkv-status",
        "data-player-subtitle-stack",
        "data-player-stage",
        "data-player-media",
        "data-player-subtitles",
        "data-player-subtitles-translation",
        "data-player-transcript",
        "data-player-transcript-list",
        "data-player-transcript-empty",
        "data-player-breakdown",
        "data-player-breakdown-bar",
        "data-player-breakdown-total",
        "data-player-breakdown-known",
        "data-player-breakdown-learning",
        "data-player-breakdown-unknown",
        "data-player-breakdown-ignored",
        "data-player-empty",
        "data-player-fullscreen",
        "id=\"term-panel\"",
        "partials/shortcut_config.html",
        "/static/player.js",
    ] {
        assert!(player.contains(hook), "missing hook in player.html: {hook}");
    }
    let player_cues = include_str!("../templates/partials/player_cues.html");
    for hook in [
        "data-start-ms",
        "data-end-ms",
        "player-cue-primary",
        "player-cue-line",
        "partials/word_span.html",
    ] {
        assert!(
            player_cues.contains(hook),
            "missing hook in player_cues.html: {hook}"
        );
    }
    let translation_cues = include_str!("../templates/partials/player_translation_cues.html");
    for hook in [
        "data-start-ms",
        "data-end-ms",
        "player-cue-translation",
        "player-cue-line",
    ] {
        assert!(
            translation_cues.contains(hook),
            "missing hook in player_translation_cues.html: {hook}"
        );
    }
    assert!(
        !translation_cues.contains("word_span.html"),
        "translation cues must stay plain text"
    );
    let player_js = include_str!("../static/player.js");
    for hook in [
        "/player/subtitles",
        "track=translation",
        "URL.createObjectURL",
        "URL.revokeObjectURL",
        "requestAnimationFrame",
        "htmx.process",
        "fullscreenchange",
        "data-player-translation-input",
        "data-player-toggle-transcript",
        "data-player-transcript-list",
        "data-transcript-row",
        "scrollTo",
        "prefers-reduced-motion",
        "has-transcript",
        "player-focus-mode",
        "data-player-toggle-focus",
        "data-player-focus-exit",
        "player-focus-panel-close",
        "data-player-breakdown",
        "aria-pressed",
        "/player/mkv/tracks",
        "/player/mkv/extract",
        "data-player-mkv-panel",
        "data-player-mkv-primary",
        "data-player-mkv-translation",
        "data-player-mkv-apply",
        "need_more",
        "AbortController",
        "image_subtitle",
    ] {
        assert!(player_js.contains(hook), "missing hook in player.js: {hook}");
    }

    let base = include_str!("../templates/base.html");
    for hook in ["data-help-toggle", "id=\"help-panel\"", "data-nav=\"player\""] {
        assert!(base.contains(hook), "missing hook in base.html: {hook}");
    }
    let shortcuts = include_str!("../templates/partials/shortcut_config.html");
    for hook in [
        "id=\"shortcut-config\"",
        "data-unknown",
        "data-translate",
        "data-lookup",
        "data-lookup-label",
    ] {
        assert!(
            shortcuts.contains(hook),
            "missing hook in shortcut_config.html: {hook}"
        );
    }
}

#[test]
fn script_hooks_and_events_survive() {
    // app.js is served as the concatenation of its parts (see
    // static/app_parts/README.md); mirror that assembly here.
    let js = concat!(
        include_str!("../static/app_parts/01-core.js"),
        include_str!("../static/app_parts/02-nav-library.js"),
        include_str!("../static/app_parts/03-help.js"),
        include_str!("../static/app_parts/04-term-updates.js"),
        include_str!("../static/app_parts/05-quick-lookup.js"),
        include_str!("../static/app_parts/06-undo-panel.js"),
        include_str!("../static/app_parts/07-chapters-reader.js"),
        include_str!("../static/app_parts/08-vocabulary.js"),
        include_str!("../static/app_parts/09-analyze-settings.js"),
        include_str!("../static/app_parts/10-frequency-review.js"),
        include_str!("../static/app_parts/11-import-scan.js"),
        include_str!("../static/app_parts/12-reader-continuous.js"),
        include_str!("../static/app_parts/13-pagejump-misc.js"),
        include_str!("../static/app_parts/14-stats.js"),
    );
    for hook in [
        "termUpdated",
        "panelStatusChanged",
        "vocabulary-search",
        "htmx:configRequest",
        "htmx:afterSwap",
        "wordbytes.theme",
        "wordbytes.reader.fontPercent",
        "data-reader-dark",
        "data-reader-focus-toggle",
        "data-analyze-select-all",
        "data-key-capture",
        "data-modifier-capture",
        "reader-display",
        "data-base-suggest",
        "base-suggestions",
        "data-base-suggestion-index",
        ".reader-text, .player-subtitles",
    ] {
        assert!(js.contains(hook), "missing hook in app.js: {hook}");
    }
}

#[test]
fn shared_template_macros_keep_the_ui_contract_hooks() {
    let macros = include_str!("../templates/partials/macros.html");
    for hook in [
        "article-badge",
        "status-badge",
        "term-rank",
        "sentence-translate-link",
        "data-sentence-translate",
        "Translate sentence",
        "data-frequency-rank",
        "data-base-rank",
        "dict-lookup",
        "data-dict-lookup",
        "meaning-cell",
        "meaning-missing",
        "separable-hint",
        "compound-hint",
        "data-quick-lookup-open",
    ] {
        assert!(macros.contains(hook), "missing macro hook: {hook}");
    }
    for template in [
        include_str!("../templates/partials/term_panel.html"),
        include_str!("../templates/partials/quick_lookup.html"),
        include_str!("../templates/partials/analyze_results.html"),
        include_str!("../templates/partials/vocabulary_table.html"),
        include_str!("../templates/study_list.html"),
        include_str!("../templates/lab_review.html"),
    ] {
        assert!(template.contains("partials/macros.html"));
    }
}
