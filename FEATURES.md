# WordBytes features

WordBytes is a small local app for reading German books and building your
vocabulary. Everything runs on your own computer. There is no account and
nothing is uploaded.

The basic loop is simple: read a German text, click the words you do not
know, save what they mean, and keep reading.

## Library

- Import a book by pasting text or uploading a TXT, Markdown, or EPUB file.
  EPUB books keep their chapters. Only the text is imported, and books with
  DRM protection are rejected.
- Semantic formatting from Markdown and EPUB files is kept in the reader:
  bold, italic, underline, strikethrough, superscript/subscript and inline
  code, plus subheadings, blockquotes, lists, code blocks and scene breaks.
  Fonts, colors and layout are not imported. The Display panel can hide the
  book's formatting without affecting the word-status underlines. Editing a
  Markdown page clears that page's formatting.
- Books are split into pages of about 150 words. You can choose a different
  page size when importing.
- The library table shows each book's progress, word count, a colored bar
  showing your Unknown / Learning / Known / Ignored words, and when you last
  read it. The book you read most recently is also shown at the top with a
  Continue button.
- Rename or delete books. Deleting a book removes its pages and progress,
  but your vocabulary stays.
- Pages from pasted text, TXT, and Markdown files can be edited in the
  reader. EPUB pages cannot be edited, because their page breaks come from
  the book itself.
- Importing a book does not add its words to your vocabulary. Words only
  enter your vocabulary when you save them while reading, or when you mark a
  page's unknown words as known.

## Reader

- Words are colored by status: **Unknown** is blue, **Learning** is amber,
  and Known and Ignored words look like normal text.
- Click any word to open its panel. There you can save a meaning and an
  example sentence (the sentence you clicked in is filled in for you), see
  how common the word is, and set its status. Status buttons save right
  away, and adding a meaning to an unknown word moves it to Learning.
- Hovering a word can show its meaning. This can be turned off in Settings.
- While hovering a word, the status shortcut keys set its status directly
  without opening the panel. Status changes can be undone with Ctrl+Z or
  the Undo button.
- The panel can translate the whole sentence with Google Translate. This
  needs an internet connection and only happens when you click the icon.
- Display options let you change the typeface, text size, line spacing,
  column width, and dark mode. Focus mode hides the word colors so the page
  reads like a normal book.
- **Read aloud** speaks the page with your browser's German voice.
- EPUB books show the current chapter, a contents menu, and buttons to jump
  to the previous or next chapter. You can also jump to any page by number.
- When you finish a page, press **Page read**. You can also tick "mark
  unknown words as known" to mark everything left on the page as Known.
  Reopening a book continues on the next unread page.
- For long words, the panel can show how the word is put together. For
  verbs split across a sentence, it can show the full verb.
- Keyboard: `n` and the right arrow go forward, `p` and the left arrow go
  back, `Esc` closes the panel. Status keys default to `u`, `l`, `k`, `x`
  and can be remapped in Settings.

## Grammar

- The **Grammar** tab lists German grammar topics from A1 to C1, easiest to
  hardest, with a search box and level filter. Each topic page has beginner
  notes — pattern, use, and formation — plus examples and watch-outs. The
  notes are currently in English even in the German interface.
- When you click a word in the Reader, the word panel scans that sentence
  for grammar patterns under a "Grammar in this sentence" heading. It shows
  up to three matches as chips with the topic title, level, and the matched
  evidence; solid matches are certain and the rest are marked "likely".
  Clicking a chip opens the topic, and the panel can also show the sentence
  with the matched words highlighted.

## Player

- Open a local video or audio file and play it in your browser. Files are
  never uploaded or saved, and everything resets when you reload the page.
- Subtitles come from an SRT or VTT file, or from text tracks embedded in
  an MKV file. For MKV files you pick the tracks after loading the file.
- Words in subtitles work exactly like words in the reader: same colors,
  same panel when clicked, same shortcuts.
- A second subtitle file or MKV track can be shown underneath as a plain
  translation. WordBytes does not translate subtitles itself.
- The buttons above the video show or hide Subtitle 1, Translation,
  Transcript, and Focus. The transcript is a scrollable list of all cues
  that follows playback. Clicking a cue jumps to that moment.
- Focus mode darkens everything except the video and transcript.
- Under the video, a small breakdown counts the Known, Learning, Unknown,
  and Ignored words in the German subtitles and updates as you change
  statuses.
- Limits: MP4, WebM, MP3, M4A, and OGG usually play fine. MKV playback
  depends on your browser's codecs (the embedded subtitles can still be
  loaded even when the video cannot play). Image subtitles such as PGS and
  VobSub are not supported, and files are never converted or transcoded.

## Vocabulary

- Search by word, meaning, or example sentence. Filtering by status and
  part of speech, sorting by frequency, alphabet, or recent changes, and
  paging through results are all supported. Nouns show a colored article
  (der, die, das) when one is saved.
- Add words manually, or edit any word in the same panel used in the reader.
- Change statuses for selected rows, or for everything matching the current
  filter. Both ask for confirmation first.
- "Delete untouched unknowns" removes unknown entries that have no meaning,
  example, or rank attached. Words with any saved content are kept.
- **Base words and forms**: the tabs **All**, **Base words**, and **Forms**
  separate words from their inflected forms. A form shares its base word's
  meaning, example sentence, and status. You can link a form to a base word
  by typing the base name in its panel, and detach it again later.
- **Frequency tab**: the 10,000 most common German words in blocks of 500,
  colored by status. Starting-level presets (Top 650, 1250, 2500, 5000) and
  a "Mark block Known" button let you mark a whole block known after
  confirming how many words that affects.

## Word forms

- Word forms like *Häuser* are linked to their base word (*Haus*)
  automatically. With the release zip this works out of the box; from source
  it needs Python with spaCy installed, and the app works without it.
- New imports are scanned automatically. You can also run a scan anytime
  from Settings. Only new or changed books are scanned again.
- Automatic linking only happens when the base word already exists in your
  vocabulary. Your manual links are never overwritten.
- The scan also helps recognize likely names, which are then hidden by
  default in the Study List.

## Study List

- Shows your unknown words ranked by how often they appear: across all your
  books, or restricted to a single book.
- Filters for status, minimum appearances, minimum number of books, and
  word search. Sorting is by total hits, number of books, frequency, or
  alphabet.
- Each row shows the word's meaning, how often and in how many books it
  appears, and quick buttons to mark it Known, Learning, or Ignored, or to
  send it to Review.

## Lab (experimental)

The Lab tab holds two optional tools. They work with the same books and
vocabulary as everything else.

- **Review**: spaced-repetition cards for words marked as Learning. Cards
  can be answered by revealing the meaning or by multiple choice, and are
  graded Again, Hard, Good, or Easy. "Due now" shows what is scheduled;
  "All Learning" manages every Learning word. You can also view example
  sentences from your books for a word. There are no streaks, timers, or
  daily goals.
- **Anki Export**: download your vocabulary as a TSV or CSV file for Anki,
  with word, meaning, example sentence, and tags. Choose base words or all
  words including forms, pick statuses (Learning by default), and optionally
  only words that have a meaning. The page explains the import settings.
  There is no `.apkg` export or Anki import.

## CSV import and export

- Import a file or pasted CSV from **Vocabulary → Import CSV**. Common
  encodings, separators, and column names (including German Excel exports)
  are recognized automatically.
- You always see a preview first: how many rows will be added, updated, or
  skipped. Nothing changes until you confirm. Duplicate words are merged,
  and rows with a status or meaning keep them.
- Export writes the current filter as CSV with word, meaning, example
  sentence, frequency rank, and status, plus any custom columns. Base-word
  links are not included in the export; your backup file keeps them.

## Statistics

- Words read, pages read, reading time, and your current and longest
  streaks.
- A vocabulary growth chart (Known and Learning words over time).
- Counts of base words and forms by status.
- A year heatmap of reading activity, plus words and minutes for the last
  7 and 30 days.
- Coverage: how many of the top 1k, 5k, 10k, and 20k most common words you
  already know.
- Reading time is tracked while a reader page is open. Older reads have no
  recorded time.

## Settings and your data

- Interface language (English or German; your texts stay German), and
  theme (system, light, or dark).
- Dictionary lookup links: up to five URL templates using `{WORD}`, with one
  active at a time. The default opens dict.cc.
- Hover meanings on or off, word-highlighting strength, status shortcuts,
  sentence-translation shortcut, and an optional quick-lookup modifier key.
- Word forms: run a scan, and see which model is installed.
- **Download backup** in Settings saves a copy of everything. To restore,
  close the app and replace `data\wordbytes.db` with the backup file.
- All your books, words, and settings live in that one file next to the
  app. The app only listens on your own computer (`127.0.0.1`), has no
  account and no cloud, and only uses the internet when you click a
  dictionary or translation link.

## Limits

- Windows desktop only (no phone layout). Interface in English or German;
  texts are German.
- EPUB: DRM-free, text plus semantic formatting (no fonts, colors, images
  or layout). Image-only and fixed-layout books are not supported, and EPUB
  pages cannot be edited.
- Player: playback depends on your browser's codecs. Image subtitles are
  not supported, and opened files are never saved.
- Automatic word-form matching is cautious: ambiguous forms are left
  unlinked for you to link by hand.
- CSV export does not include base-word links. Your backup file does.
