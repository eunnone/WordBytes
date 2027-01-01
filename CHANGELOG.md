# Changelog

All notable changes to WordBytes are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2027-01-01

First public release.

### Added

- **Grammar detection** — a structured German grammar catalog with a
  beginner-friendly Grammar tab (topics, patterns, examples, and lookup
  tables). Clicking a reader word also detects the grammar in its sentence
  and shows linked grammar chips in the word panel.
- **Book formatting** — semantic formatting from Markdown and EPUB files is
  kept in the reader: bold, italic, underline, strikethrough,
  superscript/subscript and inline code, plus subheadings, blockquotes,
  lists, code blocks and scene breaks. Fonts, colors and layout are not
  imported. A Display-panel toggle hides the book's formatting without
  affecting word-status underlines.
- **Linux x86_64 support** — self-contained `WordBytes-v<version>-linux-x86_64.tar.gz`
  release with bundled Python/spaCy lemmatizer, starter seed database, and
  SHA-256 checksum. Data stays beside the app when the folder is writable and
  falls back to `${XDG_DATA_HOME:-$HOME/.local/share}/wordbytes` otherwise.
- **Apple Silicon macOS support (source builds)** — platform-aware bundled
  Python path, `python3` as the default interpreter on macOS/Linux, and CI
  coverage on macOS arm64.
- **Cross-platform CI** — GitHub Actions workflow runs the Rust suite and a
  multi-worker lemmatizer smoke test on macOS arm64 and Ubuntu 22.04, builds
  and verifies the Linux tarball, and tests the read-only XDG fallback.

### Added

- **Library and import** — paste text or import TXT, Markdown, and DRM-free
  EPUB books, with chapters, page editing, rename/delete, and reading progress.
- **Reader** — page-by-page reading with click-a-word meanings, status
  highlights (Unknown, Learning, Known, Ignored), word panel with example
  sentence and base-word links, sentence translation via Google Translate,
  focus mode, dark mode, typography controls, and Read aloud.
- **Player** (session-only) — play local video or audio files with interactive
  SRT/VTT subtitles, two-slot embedded MKV text subtitle picker, optional plain
  translation subtitle track, pill display toggles, centered auto-follow
  transcript, focus/lights-out mode, and a subtitle word breakdown. Media
  files are never uploaded or saved.
- **Vocabulary** — search, filter, sort, and edit words; manage base words and
  forms; bulk status changes; ranked frequency list; cleanup of untouched
  unknown words.
- **Study List** — cross-book unknown-word list ranked by frequency, with
  per-book scope and a frequency grid.
- **Lemmatization** — optional spaCy word-form recognition (bundled Python +
  `de_core_news_md` in the release zip) that links forms such as *Häuser* to
  *Haus* and recognizes likely names, with automatic scans on import.
- **Lab (experimental)** — FSRS spaced-repetition review cards, top book
  sentence search, and Anki-friendly TSV/CSV export.
- **CSV import/export** — import with encoding, delimiter, and column-alias
  detection plus a dry-run preview; export with status and custom fields.
- **Statistics** — reading progress, vocabulary growth, vocabulary by status,
  activity heatmap, reading time, and frequency coverage.
- **Settings and data** — English/German interface, shortcut remapping,
  dictionary link templates, consistent SQLite backup download, and portable
  data storage.
- **Release tooling** — self-contained Windows zip with bundled lemmatizer
  runtime, starter seed database, and SHA-256 checksum; Linux and macOS
  build from source.
- **Licensing** — project released under the MIT License.
