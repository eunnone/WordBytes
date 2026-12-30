# WordBytes UI Audit

**Date:** 2026-12-30  
**Scope:** Whole web UI — shell/navigation, Library, Reader, Vocabulary, Study List, Frequency, Player, Statistics, Lab (home, Review, Anki Export), Settings, Grammar (index + topic pages), Import text, Import CSV, Help panel, and the word panel (including the recent compact-panel change).  
**Method:** Static review of `templates/`, `static/app.css`, `static/app.js`, `static/player.js`, plus a live pass against a **copied database** on port `8799`: 1440×950 desktop light/dark, 390×844 mobile, and full-page captures. Screenshots are saved locally under `.playwright-mcp/ui-audit/` and are not committed.  
**Constraint:** Audit only — **no application code was changed** for this report.

---

## 1. Executive summary

The app already has a coherent visual foundation (consistent tokens, serif page titles, restrained green accent, working dark theme, consistent form/card language). The biggest issues are not aesthetic chaos but **inconsistency and information density**:

| Severity | Count | Themes |
|---|---:|---|
| High | 4 | Mobile navigation hides pages; grammar content bypasses language setting; Study List action column is hard to parse; inconsistent number formatting |
| Medium | 10 | Repeated actions, mixed terminology, tiny type, oversized cards, awkward whitespace, weak save/evidence feedback in the new compact panel |
| Low / polish | 12 | Minor copy/heading mismatches, dead whitespace, small tap targets, CSS duplication |

Top 5 fixes by impact:

1. **Mobile navigation**: replace horizontal-scroll nav with a visible menu/wrap or “More” sheet.
2. **German UI / grammar content**: either localize grammar titles, labels, tables and glosses or clearly mark Grammar as English-only; right now German labels wrap English content.
3. **Study List actions**: turn `Known / Learning / Ignore / Review` into clear, appropriately styled controls; rename `Ignore` → `Ignored` and explain `Review`.
4. **Number formatting everywhere**: use thousands separators (`77,373`, `10,000`, `80,248`) consistently; Stats already does this.
5. **Library/Vocabulary row simplification**: remove repeated `Analyze` noise and nested one-item menus; hide meaningless `0 forms` values.

---

## 2. Cross-cutting findings (affect every page)

### 2.1 Navigation

| ID | Severity | Finding | Suggestion |
|---|---|---|---|
| NAV-1 | High | **Mobile nav is a horizontal scroll strip.** At 390px only Library, Grammar and Vocabulary are visible; Player, Statistics, Lab and Settings are off-screen behind a thin native scrollbar. The active page can be scrolled out of view with no cue. | Use a hamburger / “More” disclosure, allow two-row wrap, or make the nav a compact bottom bar. At minimum hide the scrollbar and add a fade/chevron affordance. |
| NAV-2 | Low | **Grammar icon** is visually denser than the other 24px line icons and reads as a small “bracketed box” at 16px. | Use a simpler single-glyph or open-book icon matching the stroke weight of Library/Vocabulary. |
| NAV-3 | Low | **Help button floats separately** on the far right of the header, far away from the nav; on mobile it shares the top line with the brand while the rest scrolls below. | Keep as is on desktop; on mobile move Help into the menu sheet so the header is a single row. |

### 2.2 Language, copy, and terminology

| ID | Severity | Finding | Suggestion |
|---|---|---|---|
| LANG-1 | High | **Grammar pages are English-only even when the UI language is Deutsch.** UI labels switch (`Wann du es benutzt`, `So wird es gebildet`, `Übersicht`), but titles, patterns, explanations, table headers, examples and glosses stay English. | Localize catalog fields (`title`, `pattern`, `use`, `formation`, `watch_out`, glosses, table titles/headers/cells) or show a clear “English only” note and keep labels English for consistency until translated. |
| LANG-2 | Medium | **Terminology is mixed across pages:** Library button says **Analyze**, destination is **Study List** with book filters; Study List row button **Review** enrolls into Lab Review; status is **Ignore** in Study List actions but **Ignored** everywhere else; Vocabulary tab title says **Frequency** while browser title says “Most frequent words” and h1 says **Vocabulary**. | Pick one verb/noun per action (`Study`, `Review`, `Ignore` vs `Ignored`) and mirror it in headings, buttons, and page titles. |
| LANG-3 | Medium | **Subtitle wrapping is inconsistent.** On Grammar and Frequency the subtitle wraps after ~55–60 characters leaving most of the header width empty; Player/Import text subtitles run full width. | Give `.page-header` subtitle a sensible max-width (e.g. 60–70ch) consistently, or let it use available width. |
| LANG-4 | Low | **Raw English template fallbacks in a few places**, while most text uses `lang.pick`: e.g. Help shortcuts legend has hard-coded `Ctrl+Z` wording outside language switching? (minor), and methodology terms like “Violet underline” are fine as labels. | Audit remaining literal strings with a `grep` pass before adding new languages. |
| LANG-5 | Low | **Grammar table content scrolls horizontally on narrow screens without a visual hint**; first column is sticky-free so context can disappear while scrolling. | Add subtle edge fade or “scroll →” hint; consider sticky first column on mobile. |

### 2.3 Data formatting & visual system

| ID | Severity | Finding | Suggestion |
|---|---|---|---|
| FMT-1 | High | **Number grouping is inconsistent.** Stats uses `36,509`, `5,296`, `1,977 / 2,000`; Library shows `80248`, `445807`; Study List shows `77373 distinct words`; Frequency shows `10000 words` and `ranks 1–10002`; Vocabulary summary uses `42,597`. | Apply one localized number formatter (thousands separators, locale-aware decimal/comma) in templates and JS counters. |
| FMT-2 | Medium | **Tiny labels / low size floor.** Many uppercase labels are `0.70–0.72rem` (~11px) — compact panel labels, grammar table headers, frequency group headings, Stats axis labels. On 1440px they are legible; at laptop scaling or mobile they are borderline. | Raise the minimum label size to ~0.78rem (12.5px) with slightly increased contrast; reserve `0.7rem` only for truly secondary metadata. |
| FMT-3 | Medium | **Inconsistent use of horizontal space.** Settings content stops around ~1,050px inside a wide container; Grammar/Frequency subtitles wrap early; Stats heatmap sits in the left third while the bar chart below spans full width; Lab cards are very wide but almost empty. | Define reusable content widths (`prose`, `form`, `wide`) and use them per page; let charts fill their card or center them. |
| FMT-4 | Medium | **Stylesheet has grown by appending overrides.** `static/app.css` is ~8,800 lines; `.term-form`, `.term-panel-content`, `.grammar-topic`, `.grammar-matches`, `.status-options` are each defined multiple times (2–3 blocks), plus 3 `!important`. | Consolidate duplicate selector blocks into a single section per component; move component-specific rules next to their section and delete dead ones. This is also a regression risk, not just cleanliness. |
| FMT-5 | Low | **Icons-only controls rely heavily on hover tooltips** (`title`), which are unavailable on touch and invisible before hover (e.g. panel Save check, dictionary link, checkbox `?` in Import text, status-bar segments). | Add `aria-label`s (many exist) and visible tooltips or inline text for primary touch controls; ensure every icon action has a focus-visible state. |

---

## 3. Page-by-page findings

### 3.1 Library (`/`)

**What works:** Clear continue-reading hero, clean title column, status bar + relative “last read”, dark mode looks solid.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **`Analyze` is repeated in the hero and in every row** as a large text+icon button. Rows already have a `…` menu, but that menu contains only **Delete**. Two competing row affordances with one of them doing very little. | Remove the per-row `Analyze` text button (or make the row title/menu entry), and put Delete/Rename directly in the row menu or as icon buttons. Keep `Analyze` only for the hero/continue card. |
| Medium | **Word counts and progress are unformatted raw integers** (`80248`), while Stats groups thousands. | Use localized grouping (`80,248`). |
| Low | **Status bars have no on-page legend**; meaning of blue/orange/green/grey segments is only in `title`/`aria-label`. | Add a small legend under the table header or in Help; show `Known / Learning / Unknown / Ignored` with matching dots. |
| Low | **Title progress `(5/5)` is glued to title with no space/visual hierarchy**, and pencils for rename appear at all times, adding noise to every row. | Style progress as muted metadata with a gap; show rename on hover/focus or use a compact edit icon. |
| Low | Row `…` menu trigger is just `…` and opens a floating panel with a single destructive action. | Use a direct delete icon with the existing inline confirm, or add useful actions (rename, open in Study List) to justify the menu. |

### 3.2 Vocabulary (`/vocabulary`)

**What works:** Filters are compact, table is readable, frequency sorting and badges are clear, top action bar is consistent with Frequency.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **100 rows per page with no page-size control**; 426-page result list creates a very long scroll (full-page capture is thousands of pixels). Study List has a `Rows` selector; Vocabulary does not. | Add a rows-per-page selector (25/50/100) or match Study List’s 200-row cap with explicit summary. |
| Medium | **Checkmark ✓ next to meanings** is unexplained except on hover (means “has example sentence”); on first load it looks like a validation badge. | Use a small speech/example icon with an accessible label, or move the indicator into the Meaning cell tooltip only; add a legend/hint. |
| Low | **`0 forms` repeated for pronouns/articles** in the Base/Forms column. | Render `—` or blank when zero; reserve the column for useful family data. |
| Low | Search placeholder truncates at desktop width (`Word, meaning, or exam…`), hiding the third searchable field. | Shorten to `Search word, meaning, example` or widen input. |
| Low | Person names in data show article badges (e.g. “die Frau” is fine; but proper names can show article badges from dictionary metadata); this is data/POS quality, not template. | Consider suppressing article badges for likely names (`likely_name`) in table cells. |

### 3.3 Vocabulary → Frequency (`/vocabulary/frequency`)

**What works:** The grid of 10k words is a distinctive, fast way to scan frequency; status pills and counts are clear; starting-level presets are useful.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **Toolbar is fragmented across three rows**: `Starting level` full-width bar, then narrow search field (~540px) alone on left, then status pills, then summary. The right half of the search row is empty. | Combine search + status filters + summary into one responsive toolbar row; put starting-level presets in a compact dropdown/menu. |
| Medium | **10,000 tiny underlined word buttons** at ~0.78rem; hard to read and scan; ranks displayed inline (`1. der`) before every word add visual noise. | Increase word font size slightly, separate rank as muted metadata, reduce hover underline; consider virtualizing or paginating groups if performance matters. |
| Low | Summary says `Showing 10000 words · ranks 1–10002` (gap between count and range is confusing). | Phrase as `10,000 words · ranks up to 10,002` or `ranked 1–10,002`. |
| Low | **Duplicate h1 “Vocabulary”** while the browser title says “Most frequent words”. | Use a clear heading `Vocabulary · Frequency` or `Most frequent words` with breadcrumb-style tab context. |

### 3.4 Study List (`/study-list`)

**What works:** On-demand filtering, name hiding, and library-wide stats work well; the book-scope mode with Analyze filters is logically connected.

| Severity | Finding | Suggestion |
|---|---|---|
| High | **Row Actions are plain grey text buttons** (`Known`, `Learning`, `Ignore`, `Review`) with weak affordance; they sit next to colored status badges and look like static labels. | Style as clearly clickable compact buttons/pills; group `Known / Learning / Ignore` visually and make `Review` a distinct secondary action. |
| Medium | **Terminology:** action says `Ignore`; status badge says `Ignored`; button `Review` actually enrolls into Lab spaced repetition with no explanation. No `Ignored` option in Status filter (only Unknown, Learning, Unknown + Learning, All). | Rename action to `Ignored`; show a tooltip/help text `Adds to Lab Review`; add Ignored to status filter if meaningful. |
| Medium | **Default depth is 200 rows** with a summary `Showing 200 of 2494…` and dense rows; no sticky header while scrolling. | Add sticky table head, or a rows selector (100/200/500); consider reducing columns by hiding Meaning when unneeded. |
| Medium | **Raw numbers:** `77373 distinct words across the library · 947 names hidden` no grouping. | Format with locale grouping. |
| Low | **Status dot + status badge duplicate status information** in the Word and Status columns. | Keep one; e.g. drop dot or replace status badge with colored dot + tooltip, freeing a column. |
| Low | **Filter bar** (Search, Status, Names, Min hits, Min books, Sort, Apply, Reset) is wide and pushes the table down; Reset is another primary-looking button. | Use a secondary `Reset` link/ghost button; collapse secondary numeric filters behind `Advanced`. |

### 3.5 Reader (`/texts/{id}`)

**What works:** Reading column is centered with comfortable typography, toolbar is minimal, underline styles distinguish statuses, dark mode is attractive, back link is clear.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **Underlines are many colors/styles simultaneously** (solid green, violet, orange dotted, etc.) and their meanings are not visible inside the reader; Help explains Word colors only qualitatively. | Add a small legend in the Display panel (or first-run hint) mapping each underline to Unknown/Learning/Known/Ignored; currently users must open Help or guess. |
| Medium | **Top toolbar is sparse and split:** `Read aloud` on the left, `Aa Display` and page number on the right with a large empty middle. Page navigation (`prev/next`) is far below the text. | Center or condense toolbar; consider sticky page controls or keyboard hint; remove redundant “Library” active nav highlight? (Library is the parent and fine.) |
| Low | **Table of contents pages look like raw text/links** in paged reading if the imported book starts with a ToC page; continuous reading scroll behaves differently from paged. | Improve heading hierarchy for ToC-like pages (e.g. lines starting “KAPITEL”) or add a native chapter list from metadata; ensure first page target is first chapter when available. |
| Low | **Display settings** only as a popover with many small controls; page count `5 / 588` visually tiny. | Make current page more prominent (`5 / 588` with label) and add a jump-to-page affordance near it. |
| Low | Hovering a word shows `title` tooltip meaning, but the colored underline and the tooltip can overlap visually; tooltip is native and inconsistent with app styling. | Use the existing custom quick-lookup/panel styling for hover tooltips, or keep native tooltip but add delay so it doesn’t flash while moving across text. |

### 3.6 Word panel (compact panel)

**What works:** Much denser now — heading is editable, POS + status fit one row, no full-width save for existing words, grammar chips are compact, sentence behind a details toggle.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **Auto-save has no visible confirmation**; edits to POS/meaning/example save silently on change. If a save fails or the panel re-renders, the user gets no “Saved” cue. | Add a transient inline “Saved” indicator near the heading Save check, or animate/briefly change the check icon; keep the manual save check as fallback. |
| Medium | **Inline rename is hidden behind a text-looking title**: no pencil icon or hover cue besides dashed underline; on touch, no hover, so users may not discover it. | Add a small pencil icon button next to the heading word (reuse existing pencil partial) or a visible border on hover/focus; keep click-to-edit. |
| Medium | **Grammar evidence is only in `title` tooltip**; sentence is hidden in closed `<details>`. On touch, users cannot see why a chip matched until tapping “Show sentence”; evidence/trigger is lost. | Show a small evidence token under/inside each chip (e.g. `weil` / `wird … gepflanzt`) or open the sentence details by default when there is 1 match. |
| Medium | **Base word section remains expanded by default when empty** (we intentionally deferred this earlier), adding ~160px of noise. | Default collapsed when no parent/forms; show one-line summary `Base word: word` with inline Detach when set. |
| Low | Status pills hide native radio controls (`opacity:0`) and rely on `:has(input:checked)` styling; keyboard focus ring exists, but selected pill is not exposed as `aria-pressed`/radio state beyond native input. | Keep native radio accessible but ensure focus ring is visible in all browsers; consider `accent-color` dots inside pills for clarity. |
| Low | Grammar chips max-width `14rem` truncates long titles like “Konjunktiv II for politeness, suggestions, advice…” with no visible ellipsis tooltip on touch. | Show 2 lines (`-webkit-line-clamp: 2`) instead of single-line nowrap, or shorten titles. |
| Low | New-word panel still shows the full-width Save bar and Base word helper copy; long helper paragraph pushes grammar section down. | Collapse helper copy behind `?` info tooltip; keep Save for new words. |

### 3.7 Grammar tab & topic pages

**What works:** Ranked list with search and level filter is straightforward; topic pages now have plain-language Use text, friendly section order, overview tables, and strong dark-mode rendering. Pattern/tables display nicely.

| Severity | Finding | Suggestion |
|---|---|---|
| High | **Grammar content does not follow UI language** (see LANG-1). Topic pages mix German section headings with English titles/pattern/table header/glosses. | Localize the catalog or clearly label the tab as English content. |
| Medium | **179-row flat index** creates an extremely long page (~11,000px). No level section headers/jump links; row cards are tall for one-line titles. | Group by level with sticky section headers (`A1`, `A2`, …) and quick-jump chips; or paginate/collapse levels. Reduce row padding slightly. |
| Medium | **Topic pages repeat the level + “Grammar note” kicker above the title**, and then every related link repeats a level badge; at a glance most of the visual weight is tiny uppercase labels. | Keep one level badge in the pattern/meta line; use plain related links with small muted level text instead of pill badges. |
| Low | **Pattern line uses raw grammar jargon and slash alternatives** (`der/das/die vs ein/eine/ein – and bare nouns`, `V + Partizip II`) which can intimidate beginners even though Use is now simple. | Rewrite pattern lines into friendlier formula-style headings (e.g. `the + adjective + noun`), or add a one-line “formula” translation next to technical terms. |
| Low | **Tables have no sort/visual emphasis** and on mobile only horizontal scrolling is available; wide tables (Konjunktiv II) get cramped. | Add subtle first-column emphasis (already) and ensure row header cells use `<th scope="row">` for screen readers; add scroll hint. |
| Low | **Grammar index empty state** shows a button to clear filters, but the Filter button stays next to Reset; when filters are active, both Reset link and filter button exist with similar weight. | Make Reset a subtle text button; keep only one primary action. |

### 3.8 Statistics (`/stats`)

**What works:** Clear top-line KPIs, consistent two-column cards, good typography, meaningful palette, dark mode good.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **Reading activity heatmap only uses the left ~35% of the card**, leaving large empty space on the right; the bar chart beneath spans full width. | Center/enlarge heatmap cells or put the legend and summary stats alongside the heatmap in a two-column layout; align chart widths. |
| Medium | **Axis labels and small annotations are very tiny and low contrast** (`0`, `7,500`, `15,000`, dates, weekday labels); they are easy to miss at normal zoom. | Increase chart label size/contrast; thin axis labels if needed. |
| Low | **Vocabulary growth graph has no visible y-value units/context for the steep jump**, and “≈ +265 known / day” appears only in top legend; the sharp cliff can look like a data error. | Add hover tooltips/point labels, and maybe annotate import/scan events; show “known base words” in axis title. |
| Low | **Status/coverage tables repeat status labels** and metrics in two side-by-side blocks with different alignment; coverage `Top 1k` rows show raw `992 / 1,000` and bold percentage; could unify as a compact two-column card. | Acceptable; just align row heights and typography between the two cards. |
| Low | `READING TIME 5 h 21 min` vs `Last 30 days 321 min` mixes hour/minute and minutes-only formats. | Use one duration format (`5 h 21 min`, `5 h 21 min` for 30 days) or clarify “30-day total”. |

### 3.9 Player (`/player`)

**What works:** Calm empty state, clear three-file picker, consistent card/pill design.

| Severity | Finding | Suggestion |
|---|---|---|
| Low | **Disabled toolbar pills are almost invisible** against the card; when idle, the entire control row looks broken/empty. | Increase disabled contrast slightly or hide the toolbar until media is loaded, showing only the empty state. |
| Low | **Native file inputs** (`Choose File / No file chosen`) clash visually with the custom card/buttons; the text is browser-styled and wraps inconsistently. | Use a styled file-picker label/button matching app buttons with filename display, or accept native but align `input[type=file]` width/font. |
| Low | **Player empty hint** says “Pick a video or audio file above…” while buttons below are disabled and may be overlooked; fine, but the file picker is inside a card and the play area below is a separate white card. | Merge empty media area into the picker card, or hide the two-pill toolbar until a file is loaded to reduce visual noise. |

### 3.10 Lab (`/lab`, `/lab/review`, `/lab/anki-export`)

**What works:** Review flow is clear and calm (single focused card, keyboard hint); Anki export page explains columns well.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **Lab landing cards are nearly empty**: two wide cards with only title + one button, lots of white space. | Add one-line descriptions/usage bullets and card icons, or shrink cards to half-width tiles; show due count/last export as useful context. |
| Medium | **Review page card sits left with large blank right side**; card-mode toggles are split across the full width (`QUEUE` left, `CARD MODE` right) so related controls are far apart. | Constrain the review workspace to a centered column (`max-width: 46rem`) and put `QUEUE` and `CARD MODE` in one toolbar row above the card. |
| Low | **Raw counts `157 due now · 161 Learning cards`** could be a compact stat pair with labels; fine but inline text is weak hierarchy. | Use the same KPI label/value pattern as Statistics or a subtle status line. |
| Low | **Anki Export page** lacks a back link to Lab overview? It includes Lab nav pills (`Review`/`Anki Export`) probably; verify active state. Screenshot not captured; template includes `partials/lab_nav.html`. Fine, just ensure `Review` and `Anki Export` pills are centered/consistent with Queue/Mode pills. | — |

### 3.11 Settings (`/settings`)

**What works:** Immediate-apply model, clear sections, good keyboard shortcut editor, readable forms, dark theme fine.

| Severity | Finding | Suggestion |
|---|---|---|
| Medium | **Content column stops at ~1,050px while container is 1,280px**, leaving a dead right gutter; long labels wrap tightly in the left column (`Violet underline` description wraps in narrow column) while controls use only half width. | Either make Settings a centered narrow card column (e.g. max-width 56rem) with consistent spacing, or allow the sections to use full width with two-column form grids. |
| Medium | **Section visual hierarchy is flat**: `Language`, `Appearance`, `Dictionary`, `Reading`, `Violet underline`, `Word forms`, `Keyboard shortcuts`, `About and diagnostics` all use similar heading weights with inconsistent spacing/dividers; some look like inline labels not sections. | Use a consistent section card/divider with clear h2 headings; group related controls under `General`, `Reading`, `Data & Diagnostics`. |
| Low | **Database path wraps mid-path** in About and diagnostics, exposing full local path; ugly line break. | Show filename + size, with full path only in a tooltip/expandable details. |
| Low | **Keyboard shortcut boxes** are large and mixed with normal buttons; `QUICK LOOKUP` shows `OFF` as big text. | Keep key capture boxes uniform height; show “Off” as a muted toggle/label rather than a full-size key box. |
| Low | **Radio pills** (Language/Theme/Dictionary templates) and **checkbox** (Show meaning on hover) use different control visual languages in same form rows. | Acceptable, but align vertical baselines and sizes (Theme pills are ~34px tall, checkbox row ~18px). |

### 3.12 Import text (`/texts/new`) & Import CSV (`/import`)

**What works:** Clean forms, helpful hints, clear primary actions.

| Severity | Finding | Suggestion |
|---|---|---|
| Low | **Import text** page uses a full-width form with a huge 12-row textarea; the right side of the Title row is field `Words per page`, fine, but the `?` help button beside “Lemmatize this book automatically” is tiny and icon-only. | Make the help icon 24px touch target and add an obvious tooltip; consider placing the option below/next to the label with shorter helper text. |
| Low | **File inputs are native** (`Choose File / No file chosen`) inside a styled input bar; text shifts to the browser default font/size. | Style `input[type=file]` consistently or use a custom button+filename pair. |
| Low | **CSV Import** always shows the upload form below the preview/commit panel; when import is complete it still invites another preview. Fine, but the completion message and the upload card compete. | After commit, collapse the upload form behind “Import another CSV” or dim it. |

### 3.13 Help panel

**What works:** Sensible steps, keyboard table, quick colors.

| Severity | Finding | Suggestion |
|---|---|---|
| Low | **Word colors legend** shows four labels but only Unknown/Learning have status CSS classes; Known and Ignored appear as plain text, so the legend is not actually color-coded for two statuses. | Apply matching status/color classes (or dots) to all four labels. |
| Low | Help panel mentions `Lemmatize builds the lemma index with spaCy` — internal tooling term shown to end users. | Rewrite as `Rebuild word index` / `Word forms` and mention spaCy only in Settings/diagnostics. |

### 3.14 Error/404 page (`templates/error.html`)

**What works:** Simple centered card with action.

| Severity | Finding | Suggestion |
|---|---|---|
| Low | **“Back to library” button remains on 404 while main nav already has Library active**; ui_hooks intentionally permits it on error pages. | Fine for error recovery; ensure spacing is consistent with app empty states. |

---

## 4. Simplification opportunities (biggest ROI)

1. **One shared page-header pattern** with title + optional subtitle + actions; fixes Grammar/Frequency wrapping and spacing inconsistencies across Library, Vocabulary, Study List, Settings.
2. **One data-table component style** (`table` + toolbar + summary + pagination): Vocabulary, Study List, Library share structure; normalize row height, button styles, summary formatting and rows-per-page controls.
3. **One status visual language**: colored pills/dots are reused in Vocabulary, Study List, Frequency, Library, Help, Study List filters. Consolidate CSS classes (`status-*`, `dot-*`, `bar-*`) and use them consistently (Ignore → Ignored, Help legend colors).
4. **One modal/popover convention**: Library delete uses `…` row menu; vocabulary delete in panel uses inline confirmation; other destructive actions use confirm dialogs. Pick one inline-confirm pattern.
5. **Localize or isolate grammar content** via a language field in catalog (`lang`), or ship a German translation map for titles/table headers/UI glosses; at minimum hide DE labels behind an English-content notice.
6. **Reduce Lab landing page** to a compact two-tile overview with descriptions + last activity; reuse the same tile style for Lab/Anki/Review navigation.
7. **CSS cleanup**: remove duplicated `.term-form`/`.term-panel-content`/`.grammar-*` override blocks from the appended end section and merge them into their component sections; add a quick CSS lint check (duplicate selectors) to keep the file from growing unbounded.

---

## 5. What is already good (keep)

- Coherent design tokens and typography (serif headings + clean sans UI) across light and dark themes.
- Dark mode is thoughtfully tuned (surface elevation, borders, muted labels) and holds up on Library/Grammar/Reader.
- Reader interaction model is strong: click word → compact panel, status color language, undo toast, keyboard shortcuts, focus mode.
- Compact word panel direction is right: one-row POS/status, inline rename, auto-save, grammar at bottom.
- Grammar content rewrite and tables significantly improve the topic pages; the data model (`match` specs + topics + tables) is clean and embeddable.
- Onboarding/help/empty states exist on all primary pages; no dead-end screens observed.
- Responsive tables already use `.table-scroll`; mobile Library stacked cleanly.

---

## 6. Suggested implementation order

### P1 — fix before adding features
1. Mobile nav: wrap/menu or bottom nav; hide native horizontal scrollbar.
2. Localize grammar content OR clearly mark it English-only; stop German/English mixed headings.
3. Study List actions: proper button hierarchy, rename Ignore → Ignored, explain Review; simplify row layout.
4. Global number formatting (Library, Study List, Frequency, Vocabulary, Stats, Grammar counts).

### P2 — clarity & polish
5. Library row simplification (remove repeated Analyze, direct delete/rename or useful menu).
6. Vocabulary page-size selector + ✓ example indicator clarity + `0 forms` → `—`.
7. Settings column/section hierarchy; Lab landing cards; Stats heatmap width/labels.
8. Grammar index grouping/jump links; reduce repetitive level badges on topic pages.
9. Compact panel: add save feedback + pencil rename affordance; show grammar evidence on touch; default-collapse empty Base word.

### P3 — maintainability & a11y polish
10. Consolidate duplicated CSS blocks; introduce shared page header/table/status patterns.
11. Raise minimum label size and touch targets; fix Help color legend and small icon-only button labels.
12. Import file-picker styling; CSV post-commit collapse; Player disabled-toolbar contrast.
13. Reader underline legend and toolbar/page-control polish.

---

*End of report. No application code, styles, templates, or scripts were modified during this audit; only this report and local screenshots under `.playwright-mcp/ui-audit/` were created.*
