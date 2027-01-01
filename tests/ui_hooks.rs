//! Guardrails for the UI contract between templates, JavaScript and CSS.
//!
//! Templates/JS/CSS are embedded in the binary; these assertions pin the hooks
//! that the scripts and regression tests rely on. Update them in the same
//! change that intentionally renames a hook.
//!
//! Consolidated from seven per-page tests into data-driven scans: the hook
//! inventory is unchanged, only the repetition is gone.

fn assert_hooks(file: &str, content: &str, hooks: &[&str]) {
    for hook in hooks {
        assert!(content.contains(hook), "missing hook in {file}: {hook}");
    }
}

/// Concatenates a `static/*_parts/` directory in filename order, mirroring
/// the assembly in `src/web/mod.rs` (README files are skipped).
fn read_parts(dir: &str, extension: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("static")
        .join(dir);
    let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", root.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension))
        .collect();
    paths.sort();
    let mut combined = String::new();
    for path in paths {
        combined.push_str(
            &std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display())),
        );
    }
    combined
}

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
fn template_hooks_survive() {
    let reader = include_str!("../templates/reader.html");
    let page = include_str!("../templates/partials/reader_page.html");
    let footer = include_str!("../templates/partials/reader_footer.html");
    let reader_all = format!("{reader}\n{page}\n{footer}");
    assert_hooks(
        "reader/page/footer templates",
        &reader_all,
        &[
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
            "data-reader-format-toggle",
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
        ],
    );
    let paragraphs = include_str!("../templates/partials/reader_paragraphs.html");
    assert_hooks("reader_paragraphs.html", paragraphs, &["partials/word_span.html"]);
    let word_span = include_str!("../templates/partials/word_span.html");
    assert_hooks("word_span.html", word_span, &["hx-target=\"#term-panel\""]);
    assert!(!reader.contains("fonts.googleapis"));
    assert!(!reader.contains("fonts.gstatic"));

    let panel = include_str!("../templates/partials/term_panel.html");
    assert_hooks(
        "term_panel.html",
        panel,
        &[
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
        ],
    );
    assert!(
        !panel.contains("<svg"),
        "panel should use icon partials, not inline svg"
    );
    let context = include_str!("../templates/partials/panel_context.html");
    assert_hooks(
        "panel_context.html",
        context,
        &[
            "name=\"context\"",
            "name=\"text_id\"",
            "name=\"sentence\"",
            "name=\"sentence_index\"",
        ],
    );

    let macros = include_str!("../templates/partials/macros.html");
    assert_hooks(
        "macros.html",
        macros,
        &[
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
        ],
    );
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

    let page_tables: &[(&str, &str, &[&str])] = &[
        (
            "library.html",
            include_str!("../templates/library.html"),
            &[
                "site-search-input",
                "library-search",
                "class=\"row-menu\"",
                "data-rename-trigger",
                "data-delete-form",
                "data-delete-start",
                "data-delete-cancel",
                "library-table",
            ],
        ),
        (
            "vocabulary.html",
            include_str!("../templates/vocabulary.html"),
            &[
                "data-vocabulary-filters",
                "id=\"vocabulary-results\"",
                "class=\"vocab-tabs\"",
            ],
        ),
        (
            "partials/vocabulary_results.html",
            include_str!("../templates/partials/vocabulary_results.html"),
            &["data-confirm-bulk", "data-confirm-cleanup"],
        ),
        (
            "partials/vocabulary_oob.html",
            include_str!("../templates/partials/vocabulary_oob.html"),
            &["id=\"export-link\"", "id=\"vocab-tabs\""],
        ),
        (
            "study_list.html",
            include_str!("../templates/study_list.html"),
            &[
                "id=\"analyze-filters\"",
                "id=\"analyze-results\"",
                "id=\"term-panel\"",
            ],
        ),
        (
            "partials/analyze_results.html",
            include_str!("../templates/partials/analyze_results.html"),
            &["id=\"analyze-bulk\"", "data-analyze-select-all"],
        ),
        (
            "settings.html",
            include_str!("../templates/settings.html"),
            &[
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
            ],
        ),
        (
            "lab_review.html",
            include_str!("../templates/lab_review.html"),
            &[
                "data-review-card",
                "data-review-reveal",
                "data-review-grade",
                "data-review-choice",
                "data-review-sentences-button",
                "data-review-learning-list",
                "review-delete-button",
                "review-sort-link",
            ],
        ),
        (
            "vocabulary_frequency.html",
            include_str!("../templates/vocabulary_frequency.html"),
            &[
                "data-frequency-list",
                "data-frequency-group",
                "data-frequency-word",
                "data-frequency-search",
                "data-status-filter",
                "data-frequency-levels",
                "data-mark-preset",
                "data-mark-block",
                "data-frequency-confirm-template",
            ],
        ),
        (
            "player.html",
            include_str!("../templates/player.html"),
            &[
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
            ],
        ),
        (
            "partials/player_cues.html",
            include_str!("../templates/partials/player_cues.html"),
            &[
                "data-start-ms",
                "data-end-ms",
                "player-cue-primary",
                "player-cue-line",
                "partials/word_span.html",
            ],
        ),
        (
            "partials/player_translation_cues.html",
            include_str!("../templates/partials/player_translation_cues.html"),
            &[
                "data-start-ms",
                "data-end-ms",
                "player-cue-translation",
                "player-cue-line",
            ],
        ),
        (
            "static/player.js",
            include_str!("../static/player.js"),
            &[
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
            ],
        ),
        (
            "base.html",
            include_str!("../templates/base.html"),
            &["data-help-toggle", "id=\"help-panel\"", "data-nav=\"player\""],
        ),
        (
            "partials/shortcut_config.html",
            include_str!("../templates/partials/shortcut_config.html"),
            &[
                "id=\"shortcut-config\"",
                "data-unknown",
                "data-translate",
                "data-lookup",
                "data-lookup-label",
            ],
        ),
    ];
    for (file, content, hooks) in page_tables {
        assert_hooks(file, content, hooks);
    }
    let translation_cues = include_str!("../templates/partials/player_translation_cues.html");
    assert!(
        !translation_cues.contains("word_span.html"),
        "translation cues must stay plain text"
    );
}

#[test]
fn stylesheet_and_script_hooks_survive() {
    let css = read_parts("css_parts", "css");
    assert_hooks(
        "app.css",
        &css,
        &[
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
        ],
    );

    let js = read_parts("app_parts", "js");
    assert_hooks(
        "app.js",
        &js,
        &[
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
            // Migrated from web_reader.rs::keyboard_status_saves_and_panel_is_sticky.
            "htmx.trigger(form, \"submit\")",
            "data-confirm-bulk",
            "data-confirm-template",
            "confirmMessage",
            "addEventListener(\"change\"",
            "target.form",
            "quick-status",
            "hoveredWord",
            "statusShortcuts",
        ],
    );
    assert_hooks("app.css", &css, &["position: sticky"]);
}
