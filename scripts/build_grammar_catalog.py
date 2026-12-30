#!/usr/bin/env python3
"""Build the structured grammar catalog (grammar_catalog.json) from the
authored topic notes in ``WordBytes + Grammatik/authored/*.md``.

One JSON object per topic: slug, title, CEFR level, pattern, source,
use/formation lines, examples (text with **highlight**, plain text, gloss),
watch-out note and related slugs. Ordered A1 -> C1 as in the notes.
This is data only - no app code consumes it yet.
"""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUTHORED = ROOT / "WordBytes + Grammatik" / "authored"
OUT = ROOT / "grammar_catalog.json"
FILES = ["a1.md", "a2.md", "b1.md", "b2c1a.md", "b2c1b.md"]

LEVEL_RANK = {"A1": 1, "A2": 2, "B1": 3, "B2": 4, "C1": 5}
FIELD_RE = re.compile(r"^- (Pattern|Source|Use|Formation|Examples|Watch out|Related):\s*(.*)$")
HEADING_RE = re.compile(r"^##\s+(\S+)\s+—\s+(.*)$")
LEVEL_RE = re.compile(r"\((A1|A2|B1|B2/C1|B2|C1)\)\s*$")


def parse_example(raw: str) -> dict:
    if " — " in raw:
        text, gloss = raw.split(" — ", 1)
    else:
        text, gloss = raw, ""
    bold = re.search(r"\*\*(.+?)\*\*", text)
    return {
        "text": text.strip(),
        "plain": text.replace("**", "").strip(),
        "highlight": bold.group(1) if bold else None,
        "gloss": gloss.strip(),
    }


def parse_section(heading: str, body: str, source_file: str) -> dict:
    m = HEADING_RE.match(heading)
    slug, title = m.group(1), m.group(2).strip()
    level = None
    lm = LEVEL_RE.search(title)
    if lm:
        level = lm.group(1)
        title = title[: lm.start()].strip()
    rank = LEVEL_RANK.get((level or "A1").split("/")[0].split("+")[0], 1)

    fields: dict[str, list[str]] = {}
    current = None
    for line in body.splitlines():
        fm = FIELD_RE.match(line)
        if fm:
            current = fm.group(1)
            fields.setdefault(current, [])
            if fm.group(2):
                fields[current].append(fm.group(2))
            continue
        if current is None or not line.strip():
            continue
        sub = line.strip()
        if sub.startswith("- "):
            fields[current].append(sub[2:])
        else:  # wrapped continuation of the previous line
            if fields[current]:
                fields[current][-1] += " " + sub
            else:
                fields[current].append(sub)

    def joined(name: str) -> str:
        return " ".join(fields.get(name, [])).strip()

    related = re.findall(r"#([a-z0-9][a-z0-9-]*)", " ".join(fields.get("Related", [])))
    return {
        "slug": slug,
        "title": title,
        "level": level or "A1",
        "level_rank": rank,
        "pattern": joined("Pattern"),
        "use": fields.get("Use", []),
        "formation": fields.get("Formation", []),
        "examples": [parse_example(e) for e in fields.get("Examples", [])],
        "watch_out": joined("Watch out") or None,
        "related": related,
        "_source_file": source_file,
    }


def fold_match_words(value):
    """Lowercase and fold ß->ss in every word list the Rust detector compares
    against folded sentence tokens."""
    word_keys = {"words", "aux", "suffixes", "exclude", "prefixes", "parts"}
    if isinstance(value, str):
        return value.lower().replace("ß", "ss")
    if isinstance(value, list):
        return [fold_match_words(item) for item in value]
    if isinstance(value, dict):
        return {key: (fold_match_words(item) if key in word_keys else item)
                for key, item in value.items()}
    return value


def main() -> int:
    from grammar_match_specs import SPECS
    from grammar_tables import TABLES

    topics = []
    for fname in FILES:
        text = (AUTHORED / fname).read_text(encoding="utf-8")
        sections = re.split(r"(?m)^(?=## )", text)
        for sec in sections:
            lines = sec.splitlines()
            if not lines or not HEADING_RE.match(lines[0]):
                continue
            topic = parse_section(lines[0], "\n".join(lines[1:]), fname)
            topic["order"] = len(topics) + 1
            topics.append(topic)

    slugs = [t["slug"] for t in topics]
    dupes = sorted({s for s in slugs if slugs.count(s) > 1})
    dangling = sorted(
        {r for t in topics for r in t["related"] if r not in set(slugs)})
    thin = [t["slug"] for t in topics if not t["examples"] or not t["pattern"]]
    print(f"topics: {len(topics)}  duplicate slugs: {dupes}")
    print(f"dangling related refs: {dangling}")
    print(f"topics missing pattern/examples: {thin}")

    unknown_specs = sorted(set(SPECS) - set(slugs))
    if unknown_specs:
        print(f"match specs for unknown slugs: {unknown_specs}")
    unknown_tables = sorted(set(TABLES) - set(slugs))
    if unknown_tables:
        print(f"tables for unknown slugs: {unknown_tables}")
    for table_slug, tables in TABLES.items():
        for table in tables:
            for row in table["rows"]:
                if len(row) != len(table["headers"]):
                    print(f"table row width mismatch: {table_slug}: {row}")
    for topic in topics:
        spec = SPECS.get(topic["slug"])
        topic["match"] = fold_match_words(spec) if spec else None
        topic["tables"] = TABLES.get(topic["slug"], [])
    covered = sum(1 for t in topics if t["match"])
    with_tables = sum(1 for t in topics if t["tables"])
    print(f"match specs: {covered}/{len(topics)} topics")
    print(f"tables: {with_tables} topics")

    catalog = {
        "version": 2,
        "generated_by": "scripts/build_grammar_catalog.py",
        "source_files": FILES,
        "topic_count": len(topics),
        "topics": topics,
    }
    OUT.write_text(json.dumps(catalog, ensure_ascii=False, indent=1) + "\n",
                   encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size // 1024} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
