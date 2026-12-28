# WordBytes

**Read German, watch German, and build your vocabulary as you go.**

WordBytes is a local Windows app for reading German books and watching videos
with subtitles. Click any word to see its meaning and track what you want to
learn. Everything runs on your machine and stays in one local database. No
account, no cloud, no installation needed.

![WordBytes Reader](docs/screenshots/reader.png)

## Features

- **Reader**: import TXT, Markdown, or DRM-free EPUB books (or paste text);
  click words for meanings, mark them Unknown / Learning / Known / Ignored,
  adjust typography and dark mode, use Focus mode, Read aloud, and sentence
  translation.
- **Player**: play local video or audio with interactive subtitles from SRT,
  VTT, or embedded MKV text tracks. Add a second subtitle file as a
  translation, open the transcript sidebar, and click words just like in the
  Reader. Nothing you play is uploaded or saved.
- **Vocabulary & Study List**: search, filter, sort, and edit words; word
  forms such as *Häuser* are matched to *Haus* automatically; see the most
  frequent unknown words across all your books.
- **Statistics**: reading progress, vocabulary growth, activity heatmap,
  reading time, and frequency coverage.
- **Extras**: CSV import/export, English/German interface, backup download,
  and an experimental **Lab** with spaced-repetition review and Anki export.

For the full feature reference, see [FEATURES.md](FEATURES.md).

## Screenshots

| Player | Library |
|:---:|:---:|
| [![Player](docs/screenshots/player.png)](docs/screenshots/player.png) | [![Library](docs/screenshots/library.png)](docs/screenshots/library.png) |
| **Study List** | **Vocabulary** |
| [![Study List](docs/screenshots/study-list.png)](docs/screenshots/study-list.png) | [![Vocabulary](docs/screenshots/vocabulary.png)](docs/screenshots/vocabulary.png) |

## Download and run

1. Download the latest `WordBytes-v<version>-win64.zip` from GitHub Releases.
2. Extract the zip folder somewhere convenient and double-click
   `wordbytes.exe`.
3. Your browser opens at http://localhost:8787/ (if not, open it yourself).

The zip is self-contained: the app, a bundled German lemmatizer (Python +
spaCy), a starter vocabulary, and a plain-language end-user guide
([docs/RELEASE_README.txt](docs/RELEASE_README.txt)). Your books, words, and
progress live in `data\wordbytes.db` next to the app.

> Windows may warn that the app is unsigned. Choose **More info → Run anyway**
> if you downloaded it from the official Releases page.

## Build from source

Requires Rust 1.85+ on Windows and Python 3 only if you want to build the
release seed database.

```powershell
cargo build --release
target\release\wordbytes.exe --no-open
```

Tests:

```powershell
cargo test
python scripts\test_scripts.py
```

CLI options: `--port <PORT>`, `--db <PATH>`, `--no-open`.
Environment variables: `WORDBYTES_PORT`, `WORDBYTES_DB`, `WORDBYTES_TMP_DIR`,
`WORDBYTES_PYTHON`, `WORDBYTES_SPACY_MODEL`, `WORDBYTES_LEMMATIZER_SCRIPT`,
`WORDBYTES_LEMMA_JOBS`. CLI beats environment, environment beats default.

## Build a release zip

```powershell
powershell -ExecutionPolicy Bypass -File scripts\build_release.ps1 -Version 0.1.0
```

This runs the tests and release build, creates a clean seed database, bundles
the cached lemmatizer runtime, and writes `dist\WordBytes-v<version>-win64.zip`
with a `.sha256` checksum. Use `-SkipTests`, `-SkipBuild`, `-SkipLemmatizer`,
or `-RefreshLemmatizer` to adjust the build.

## Project layout

`src/` holds the Rust app (server, services, repositories, database).
`templates/` holds the Askama templates. `static/` has CSS, JS and fonts.
`migrations/` is the SQLite schema. `scripts/` contains the lemmatizer, seed
and release builders. `tests/` holds unit, integration, UI and performance
tests. `docs/` has guides and screenshots.

## Privacy

WordBytes listens only on `127.0.0.1`. Nothing is uploaded; external
dictionary and Google Translate links open in your browser only when you click
them. Back up your data anytime with **Settings → Download backup**.

## License

WordBytes is released under the [MIT License](LICENSE). Bundled third-party
components (htmx, fonts, and the Python/spaCy runtime) keep their own licenses.
See [CHANGELOG.md](CHANGELOG.md) for release history.
