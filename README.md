# WordBytes

**Read German, watch German, and build your vocabulary as you go.**

WordBytes is a local app for Windows, macOS (Apple Silicon), and Linux x86_64
for reading German books and watching videos with subtitles. Click any word to
see its meaning and track what you want to learn. Everything runs on your
machine and stays in one local database. No account, no cloud, no installation
needed.

![WordBytes Reader](docs/screenshots/reader.png)

## Features

- **Reader**: import TXT, Markdown, or DRM-free EPUB books (or paste text);
  click words for meanings, mark them Unknown / Learning / Known / Ignored,
  adjust typography and dark mode, use Focus mode, Read aloud, and sentence
  translation. Semantic formatting from Markdown and EPUB files (bold,
  italic, headings, lists, quotes) is preserved in the reader.
- **Grammar**: browse German grammar topics from A1 to C1 with beginner
  notes and examples. When you click a word, the word panel scans that
  sentence and shows likely grammar matches as chips linking to the topic
  notes, with the matched words highlighted in the sentence.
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

### Windows

1. Download the latest `WordBytes-v<version>-windows.zip` from the
   [GitHub Releases page](https://github.com/eunnone/WordBytes/releases).
2. Extract the zip folder somewhere convenient and double-click
   `wordbytes.exe`.
3. Your browser opens at http://localhost:8787/ (if not, open it yourself).

The zip is self-contained: the app, a bundled German lemmatizer (Python +
spaCy), a starter vocabulary, and a plain-language end-user guide
([docs/RELEASE_README.txt](docs/RELEASE_README.txt)). Your books, words, and
progress live in `data\wordbytes.db` next to the app.

> Windows may warn that the app is unsigned. Choose **More info → Run anyway**
> if you downloaded it from the official Releases page.

### Linux x86_64

There is no packaged Linux build in the current release. Build from source
as described below (`cargo build --release --locked`, then
`./target/release/wordbytes --no-open`). The browser opens at
http://localhost:8787/; use `--no-open` on WSL or headless systems. Data
stays in `data/wordbytes.db` beside the app when that folder is writable.
If the app folder is read-only, WordBytes falls back to
`${XDG_DATA_HOME:-$HOME/.local/share}/wordbytes/wordbytes.db`.

### macOS (Apple Silicon)

Source builds work on Apple Silicon and are tested in CI. A packaged `.app`
release is not produced yet; build from source as described below.

## Build from source

Requires Rust 1.85+ on Windows, macOS (Apple Silicon), or Linux x86_64. Python
3 is needed for the optional spaCy lemmatizer.

```powershell
cargo build --release
target\release\wordbytes.exe --no-open
```

On macOS and Linux the binary is `target/release/wordbytes`:

```bash
cargo build --release --locked
./target/release/wordbytes --no-open
```

The default Python command is `python` on Windows and `python3` on macOS/Linux.
In packaged builds WordBytes also looks for a bundled interpreter at
`lemmatizer/python/python.exe` (Windows) or `lemmatizer/python/bin/python3`
(macOS/Linux).

Tests:

```powershell
cargo test
python scripts\test_scripts.py
```

On macOS/Linux use `python3 scripts/test_scripts.py`.

CLI options: `--port <PORT>`, `--db <PATH>`, `--no-open`.
Environment variables: `WORDBYTES_PORT`, `WORDBYTES_DB`, `WORDBYTES_TMP_DIR`,
`WORDBYTES_PYTHON`, `WORDBYTES_SPACY_MODEL`, `WORDBYTES_LEMMATIZER_SCRIPT`,
`WORDBYTES_LEMMA_JOBS`. CLI beats environment, environment beats default.

## Build release packages

Windows zips are built from this source tree and published on the GitHub
Releases page. For Linux and macOS, build from source as described above.

The GitHub Actions workflow `.github/workflows/cross-platform.yml` runs the
Rust test suite and the lemmatizer smoke test on macOS arm64 and Ubuntu 22.04
on every push to `main`.

## Project layout

`src/` holds the Rust app (server, services, repositories, database).
`templates/` holds the Askama templates. `static/` has CSS, JS and fonts.
`migrations/` is the SQLite schema. `scripts/` contains the lemmatizer and
its tests. `tests/` holds unit, integration, UI and performance tests.
`docs/` has guides and screenshots. `.github/workflows/` holds the macOS
and Linux CI jobs.

## Privacy

WordBytes listens only on `127.0.0.1`. Nothing is uploaded; external
dictionary and Google Translate links open in your browser only when you click
them. Back up your data anytime with **Settings → Download backup**.

## License

WordBytes is released under the [MIT License](LICENSE). Bundled third-party
components (htmx, fonts, and the Python/spaCy runtime) keep their own licenses.
See [CHANGELOG.md](CHANGELOG.md) for release history.
