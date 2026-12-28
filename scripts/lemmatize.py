#!/usr/bin/env python3
"""Lemmatize WordBytes pages with spaCy and emit surface -> lemma mappings.

Wire protocol version: 2 (mirrored in src/services/lemmas/jsonl.rs).

The --check-model MODEL flag only reports whether a spaCy model package is
installed (exit 0) or missing (exit 3) for model detection in the UI.

Input is JSONL, one page per line (consecutive pages of one text share a
text_id; add a page_number field only if a caller chooses to send one):
{"text_id": 1, "content": "..."}
Consecutive pages of the same text are joined into one document so sentences
and named entities keep their context across page boundaries. Documents are
split into page-aligned chunks before spaCy runs, which keeps long books below
spaCy's maximum text length and allows several chunks to be tagged in parallel
(ProcessPoolExecutor; --jobs controls the worker count, 0 chooses automatically).

Output is JSONL, one mapping per line:
{"protocol_version": "2", "text_id": 1, "surface": "häuser", "lemma": "Haus", "lemma_key": "haus", "pos": "NOUN", "ent_type": null, "ent_hits": null, "hits": 12}

Word-like tokens (alphabetic content, optionally with internal hyphens,
apostrophes or abbreviations dots) are considered. Keys are NFC-normalized and
lowercase. Counts are grouped by (surface, lemma, POS) so homographs with
different parts of speech (Essen/NOUN vs essen/VERB) stay separate rows with
their own hit counts. The dominant named-entity label is stored per group so
the reader can identify likely names. Display lemmas are canonical: nouns and
proper nouns capitalize the first character, everything else is lowercase.
"""

import argparse
import collections
from concurrent.futures import ProcessPoolExecutor
from concurrent.futures.process import BrokenProcessPool
import importlib.util
import json
import os
import sys
import unicodedata

PROTOCOL_VERSION = "2"
ALLOWED_INNER_CHARS = "-'’.‛"

# Keep each spaCy document well below its default 1,000,000 character ceiling.
# 100k chars is roughly one to two chapters and still gives workers enough work
# to amortize IPC and model startup.
CHUNK_CHARS = 100_000
DEFAULT_JOBS = 4

_WORKER_NLP = None


def normalize_key(value):
    return unicodedata.normalize("NFC", value.strip()).lower()


def is_word_token(token):
    text = token.text
    if not any(ch.isalpha() for ch in text):
        return False
    return all(ch.isalnum() or ch in ALLOWED_INNER_CHARS for ch in text)


def canonical_display(lemma_key, pos):
    if pos in ("NOUN", "PROPN"):
        return lemma_key[:1].upper() + lemma_key[1:]
    return lemma_key


def grouped_documents(path):
    """Yield (text_id, pages) for consecutive pages of one text."""
    current_id = None
    pages = []
    with open(path, "r", encoding="utf-8-sig") as handle:
        for line in handle:
            if not line.strip():
                continue
            record = json.loads(line)
            text_id = int(record["text_id"])
            if current_id is not None and text_id != current_id:
                yield current_id, pages
                pages = []
            current_id = text_id
            pages.append(record["content"])
    if current_id is not None:
        yield current_id, pages


def iter_tasks(path):
    """Yield (text_id, chunk) lazily so large libraries are not held in memory."""
    for text_id, pages in grouped_documents(path):
        content = "\n\n".join(pages)
        for chunk in split_into_chunks(content):
            yield (text_id, chunk)


def count_tasks(path):
    return sum(1 for _ in iter_tasks(path))


def split_into_chunks(content, max_chars=CHUNK_CHARS):
    """Split a document at a paragraph/line/word boundary near max_chars."""
    length = len(content)
    start = 0
    while length - start > max_chars:
        window = content[start:start + max_chars]
        cut = window.rfind("\n\n")
        if cut < max_chars // 2:
            cut = window.rfind("\n")
        if cut < max_chars // 2:
            cut = window.rfind(" ")
        if cut <= 0:
            cut = max_chars
        yield content[start:start + cut]
        start += cut
    if start < length:
        yield content[start:]


def analyze_document(nlp, content):
    counts = collections.Counter()
    entities = collections.defaultdict(collections.Counter)
    for token in nlp(content):
        if not is_word_token(token):
            continue
        surface = normalize_key(token.text)
        lemma = normalize_key(token.lemma_ or "")
        if not surface or not lemma:
            continue
        pos = (token.pos_ or "").strip()
        lemma_key = lemma
        key = (surface, lemma_key, pos)
        counts[key] += 1
        if token.ent_type_:
            entities[key][token.ent_type_] += 1
    return counts, entities


def _init_worker(model):
    global _WORKER_NLP
    import spacy

    _WORKER_NLP = spacy.load(model, disable=["parser"])


def _analyze_chunk(task):
    text_id, content = task
    counts, entities = analyze_document(_WORKER_NLP, content)
    return text_id, dict(counts), {key: dict(value) for key, value in entities.items()}


def resolve_jobs(requested, task_count):
    if task_count <= 1:
        return 1
    if requested is not None and requested > 0:
        jobs = requested
    else:
        jobs = min(os.cpu_count() or 1, DEFAULT_JOBS)
    return max(1, min(jobs, task_count))


def model_missing_message(model):
    return (
        f"Could not load spaCy model {model!r}: package is not installed\n"
        f"Run: python -m spacy download {model}\n"
    )


def main():
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8")
    if hasattr(sys.stderr, "reconfigure"):
        sys.stderr.reconfigure(encoding="utf-8")

    parser = argparse.ArgumentParser()
    parser.add_argument("--model", default="de_core_news_md")
    parser.add_argument("--input")
    parser.add_argument(
        "--jobs",
        type=int,
        default=0,
        help="parallel worker processes (0 = automatic)",
    )
    parser.add_argument(
        "--check-model",
        metavar="MODEL",
        default=None,
        help="exit 0 when MODEL is installed, 3 when it is missing",
    )
    args = parser.parse_args()

    # Model detection is used by the web UI before a scan starts. It only
    # inspects the installed package, so it stays fast and does not import
    # spaCy itself.
    if args.check_model:
        if importlib.util.find_spec(args.check_model) is None:
            sys.exit(3)
        sys.stdout.write(args.check_model + "\n")
        return
    if not args.input:
        parser.error("the following arguments are required: --input")

    try:
        import spacy
    except ModuleNotFoundError:
        sys.stderr.write(
            "spaCy is not installed. Run:\n"
            "  python -m pip install --user spacy\n"
            f"  python -m spacy download {args.model}\n"
        )
        sys.exit(2)

    task_count = count_tasks(args.input)
    jobs = resolve_jobs(args.jobs, task_count)
    if task_count:
        current_text_id = None
        current_counts = None
        current_entities = None

        def emit_current():
            if current_counts is None:
                return
            entities = current_entities or {}
            for key in sorted(current_counts):
                surface, lemma_key, pos = key
                hits = current_counts[key]
                ent_type = entities.get(key)
                ent_best = ent_type.most_common(1) if ent_type else []
                sys.stdout.write(
                    json.dumps(
                        {
                            "protocol_version": PROTOCOL_VERSION,
                            "text_id": current_text_id,
                            "surface": surface,
                            "lemma": canonical_display(lemma_key, pos),
                            "lemma_key": lemma_key,
                            "pos": pos or None,
                            "ent_type": ent_best[0][0] if ent_best else None,
                            "ent_hits": ent_best[0][1] if ent_best else None,
                            "hits": hits,
                        },
                        ensure_ascii=False,
                    )
                    + "\n"
                )

        def merge(text_id, counts, entities):
            nonlocal current_text_id, current_counts, current_entities
            if current_text_id != text_id:
                emit_current()
                current_text_id = text_id
                current_counts = collections.Counter()
                current_entities = collections.defaultdict(collections.Counter)
            current_counts.update(counts)
            for key, ent_counts in entities.items():
                current_entities[key].update(ent_counts)

        if jobs <= 1:
            try:
                nlp = spacy.load(args.model, disable=["parser"])
            except OSError as error:
                sys.stderr.write(
                    f"Could not load spaCy model {args.model!r}: {error}\n"
                    f"Run: python -m spacy download {args.model}\n"
                )
                sys.exit(2)
            for text_id, content in iter_tasks(args.input):
                counts, entities = analyze_document(nlp, content)
                merge(text_id, counts, entities)
        else:
            if importlib.util.find_spec(args.model) is None:
                sys.stderr.write(model_missing_message(args.model))
                sys.exit(2)
            try:
                with ProcessPoolExecutor(
                    max_workers=jobs, initializer=_init_worker, initargs=(args.model,)
                ) as executor:
                    for text_id, counts, entities in executor.map(
                        _analyze_chunk, iter_tasks(args.input)
                    ):
                        merge(text_id, counts, entities)
            except BrokenProcessPool as error:
                sys.stderr.write(
                    f"Lemmatizer worker pool failed with model {args.model!r}: {error}\n"
                )
                if importlib.util.find_spec(args.model) is None:
                    sys.stderr.write(model_missing_message(args.model))
                sys.exit(2)
            except Exception as error:
                sys.stderr.write(
                    f"Lemmatizer worker failed with model {args.model!r}: {error}\n"
                )
                sys.exit(2)
        emit_current()
        sys.stdout.flush()


if __name__ == "__main__":
    main()
