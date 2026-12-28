#!/usr/bin/env python3
"""Small standard-library tests for the helper scripts (run without spaCy)."""

import importlib.util
import pathlib
import tempfile
import unittest

SCRIPTS = pathlib.Path(__file__).resolve().parent


def load_script(name):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


lemmatize = load_script("lemmatize")
build_seed_db = load_script("build_seed_db")


class LemmatizeTests(unittest.TestCase):
    def test_resolve_jobs_respects_request_and_bounds(self):
        self.assertEqual(lemmatize.resolve_jobs(3, 1), 1)
        self.assertEqual(lemmatize.resolve_jobs(8, 2), 2)
        self.assertEqual(lemmatize.resolve_jobs(2, 10), 2)
        self.assertGreaterEqual(lemmatize.resolve_jobs(0, 10), 1)

    def test_chunks_split_and_grouped_documents_keep_text_ids(self):
        content = "wort " * 30
        chunks = list(lemmatize.split_into_chunks(content, max_chars=40))
        self.assertGreater(len(chunks), 1)
        self.assertEqual("".join(chunks), content)
        with tempfile.NamedTemporaryFile("w", suffix=".jsonl", encoding="utf-8", delete=False) as handle:
            path = handle.name
            handle.write('{"text_id": 1, "content": "Haus"}\n')
            handle.write('{"text_id": 1, "content": "Baum"}\n')
            handle.write('{"text_id": 2, "content": "Katze"}\n')
        try:
            grouped = list(lemmatize.grouped_documents(path))
        finally:
            pathlib.Path(path).unlink()
        self.assertEqual([item[0] for item in grouped], [1, 2])
        self.assertEqual(grouped[0][1], ["Haus", "Baum"])

    def test_model_missing_message_uses_requested_model(self):
        message = lemmatize.model_missing_message("de_core_news_lg")
        self.assertIn("de_core_news_lg", message)
        self.assertIn("spacy download de_core_news_lg", message)


class BuildSeedDbTests(unittest.TestCase):
    def test_seed_keeps_words_and_forms_and_clears_progress(self):
        import sqlite3
        from pathlib import Path

        with tempfile.TemporaryDirectory() as tmp:
            src_path = Path(tmp) / "source.db"
            out_path = Path(tmp) / "out" / "wordbytes.seed.db"
            conn = sqlite3.connect(src_path)
            conn.executescript(
                """
                CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT);
                INSERT INTO schema_migrations VALUES (26, 'now');
                CREATE TABLE terms (
                    id INTEGER PRIMARY KEY, text TEXT, text_lc TEXT, meaning TEXT,
                    example_sentence TEXT, frequency_rank INTEGER, status INTEGER,
                    parent_id INTEGER, created_at TEXT, updated_at TEXT
                );
                INSERT INTO terms VALUES
                    (1,'Haus','haus','house','personal example',10,2,NULL,'t0','t1'),
                    (2,'Häuser','häuser','','',NULL,1,1,'t0','t1');
                CREATE TABLE term_attributes (term_id INTEGER, key TEXT, value TEXT);
                INSERT INTO term_attributes VALUES (1,'gender','das');
                CREATE TABLE texts (id INTEGER PRIMARY KEY, title TEXT);
                INSERT INTO texts VALUES (1,'My book');
                CREATE TABLE pages (id INTEGER PRIMARY KEY, text_id INTEGER);
                INSERT INTO pages VALUES (1,1);
                CREATE TABLE text_stats_dirty (text_id INTEGER PRIMARY KEY, stats_dirty_gen INTEGER, difficulty_dirty_gen INTEGER);
                INSERT INTO text_stats_dirty VALUES (1,1,1);
                CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);
                INSERT INTO settings VALUES ('language','de');
                CREATE TABLE app_meta (key TEXT PRIMARY KEY, value TEXT);
                INSERT INTO app_meta VALUES ('pos_sync_stamp','x');
                CREATE TABLE status_history (id INTEGER PRIMARY KEY, action TEXT);
                INSERT INTO status_history VALUES (1,'set');
                CREATE TABLE vocabulary_stats (id INTEGER PRIMARY KEY, untouched_unknowns INTEGER, dirty INTEGER);
                INSERT INTO vocabulary_stats VALUES (1,5,0);
                """
            )
            conn.commit()
            conn.close()

            info = build_seed_db.build_seed_db(src_path, out_path)
            self.assertEqual(info["terms"], 2)
            self.assertEqual(info["forms"], 1)

            result = sqlite3.connect(out_path)
            try:
                rows = result.execute(
                    "SELECT text, meaning, status, parent_id, example_sentence FROM terms ORDER BY id"
                ).fetchall()
                self.assertEqual(rows[0], ("Haus", "house", 0, None, ""))
                self.assertEqual(rows[1], ("Häuser", "", 0, 1, ""))
                self.assertEqual(result.execute("SELECT COUNT(*) FROM term_attributes").fetchone()[0], 1)
                for table in (
                    "texts",
                    "pages",
                    "text_stats_dirty",
                    "settings",
                    "app_meta",
                    "status_history",
                ):
                    assert result.execute(f"SELECT COUNT(*) FROM {table}").fetchone()[0] == 0, table
                self.assertEqual(
                    result.execute("SELECT dirty FROM vocabulary_stats WHERE id=1").fetchone()[0],
                    1,
                )
            finally:
                result.close()
            self.assertFalse(Path(str(out_path) + "-wal").exists())


if __name__ == "__main__":
    unittest.main()
