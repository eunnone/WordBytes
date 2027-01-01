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


if __name__ == "__main__":
    unittest.main()
