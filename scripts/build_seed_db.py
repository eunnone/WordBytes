#!/usr/bin/env python3
"""Build a clean release seed database from an existing WordBytes DB.

Keeps the vocabulary (terms, meanings, frequency ranks, attributes and
base/form links) and resets every user/book/progress/derived table. All
term statuses become Unknown (0), example sentences are cleared (they come
from personal books), and the result is vacuumed into a compact standalone
SQLite file with no WAL sidecars.

Usage:
    python scripts/build_seed_db.py --source data/wordbytes.db \
        --out staging/data/wordbytes.seed.db
"""

import argparse
import sqlite3
import sys
from pathlib import Path

# Tables whose rows are kept as-is (vocabulary data + migration state).
KEEP_TABLES = {"terms", "term_attributes", "schema_migrations"}

# User/book/progress/derived tables that must be empty in a shipped seed.
# Order matters where foreign keys are enabled: children before parents and
# review logs before review cards.
CLEAR_TABLES = [
    "review_logs",
    "review_cards",
    "review_exclusions",
    "lemma_text_entities",
    "lemma_text_index",
    "lemma_text_scans",
    "lemma_index",
    "pages",
    "chapters",
    "text_stats_dirty",
    "texts",
    "text_token_counts",
    "text_word_stats",
    "text_difficulty",
    "reading_time_daily",
    "status_history",
    "settings",
    "app_meta",
]


def existing_tables(conn):
    rows = conn.execute(
        "SELECT name FROM sqlite_master WHERE type = 'table'"
    ).fetchall()
    return {row[0] for row in rows}


def reset_seed_data(conn):
    """Reset user data/statuses in an already-copied DB connection."""
    tables = existing_tables(conn)
    if "terms" not in tables or "term_attributes" not in tables:
        raise RuntimeError(
            "source database does not contain the WordBytes vocabulary tables"
        )

    if "review_cards" in tables or "review_logs" in tables:
        # SQLite foreign keys may be off, so delete explicitly in safe order.
        pass

    for table in CLEAR_TABLES:
        if table in tables:
            conn.execute(f'DELETE FROM "{table}"')

    # All words/forms/meanings/ranks stay; progress tags reset to Unknown.
    # Example sentences came from the owner's books, so clear them.
    conn.execute(
        "UPDATE terms SET status = 0, example_sentence = '', "
        "updated_at = created_at"
    )
    if "vocabulary_stats" in tables:
        conn.execute(
            "INSERT OR REPLACE INTO vocabulary_stats (id, untouched_unknowns, dirty) "
            "VALUES (1, 0, 1)"
        )
    # Keep FTS indexes consistent after bulk resets.
    if "terms_fts" in tables:
        conn.execute("INSERT INTO terms_fts(terms_fts) VALUES('rebuild')")
    if "pages_fts" in tables:
        conn.execute("INSERT INTO pages_fts(pages_fts) VALUES('rebuild')")
    conn.commit()


def build_seed_db(source, out, allow_empty=False):
    source = Path(source)
    out = Path(out)
    if not source.is_file():
        raise FileNotFoundError(f"source database not found: {source}")
    out.parent.mkdir(parents=True, exist_ok=True)
    if out.exists():
        out.unlink()
    for suffix in ("-wal", "-shm", "-journal"):
        sidecar = Path(str(out) + suffix)
        if sidecar.exists():
            sidecar.unlink()

    # Read-only backup is safe even while the app is running and includes WAL
    # contents without touching the live database.
    uri = source.resolve().as_uri() + "?mode=ro"
    src = sqlite3.connect(uri, uri=True)
    dst = sqlite3.connect(out)
    try:
        src.backup(dst)
    finally:
        src.close()

    try:
        dst.execute("PRAGMA foreign_keys = ON")
        reset_seed_data(dst)
        dst.execute("PRAGMA journal_mode = DELETE")
        dst.execute("VACUUM")
        integrity = dst.execute("PRAGMA integrity_check").fetchall()
        if integrity != [("ok",)]:
            raise RuntimeError(f"integrity check failed: {integrity}")
        fk_errors = dst.execute("PRAGMA foreign_key_check").fetchall()
        if fk_errors:
            raise RuntimeError(f"foreign key check failed: {fk_errors[:5]}")

        terms = dst.execute("SELECT COUNT(*) FROM terms").fetchone()[0]
        forms = dst.execute(
            "SELECT COUNT(*) FROM terms WHERE parent_id IS NOT NULL"
        ).fetchone()[0]
        if terms == 0 and not allow_empty:
            raise RuntimeError(
                "source vocabulary is empty; pass --allow-empty to build anyway"
            )
        if dst.execute("SELECT COUNT(*) FROM texts").fetchone()[0] != 0:
            raise RuntimeError("texts table was not cleared")
        if dst.execute(
            "SELECT COUNT(*) FROM terms WHERE status != 0"
        ).fetchone()[0] != 0:
            raise RuntimeError("term statuses were not reset")
    finally:
        dst.close()

    return {"terms": terms, "forms": forms, "size_bytes": out.stat().st_size}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--source", required=True, help="existing WordBytes SQLite database"
    )
    parser.add_argument(
        "--out", required=True, help="path for the clean seed database"
    )
    parser.add_argument(
        "--allow-empty",
        action="store_true",
        help="allow building a seed with zero vocabulary rows",
    )
    args = parser.parse_args(argv)
    try:
        info = build_seed_db(args.source, args.out, allow_empty=args.allow_empty)
    except Exception as exc:  # noqa: BLE001 - CLI error reporting
        print(f"error: {exc}", file=sys.stderr)
        return 1
    print(
        f"Seed database written: {args.out} "
        f"({info['terms']} words, {info['forms']} forms, "
        f"{info['size_bytes'] / (1024 * 1024):.1f} MiB)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
