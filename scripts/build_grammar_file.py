#!/usr/bin/env python3
"""Assemble the single-file grammar extraction: WordBytes + Grammatik/grammar.md

Order: A1 authored notes (authored/a1.md, hand-checked against the books),
then every remaining topic from Grammatik aktiv A1-B1 (A2/B1 units, OCR
extracts) and Grammatik aktiv B2-C1 (text extracts), then Aspekte-only
topics, then appendix wordlists. Extracts are unedited source text kept
for the later authoring pass that paraphrases them into app notes.
"""

import importlib.util
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BOOKS = ROOT / "WordBytes + Grammatik"
WORK = BOOKS / "extract_work"
OUT = BOOKS / "grammar.md"

spec = importlib.util.spec_from_file_location(
    "extract_grammar", Path(__file__).with_name("extract_grammar.py"))
eg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(eg)

GA_TITLES_A2B1 = [
    (32, "Temporale Präpositionen", "A2", 80),
    (33, "Präpositionen mit Dativ", "A2", 82),
    (34, "Präpositionen mit Akkusativ", "A2", 84),
    (35, "Wechselpräpositionen mit Dativ (Wo?)", "A2", 86),
    (36, "Wechselpräpositionen mit Dativ und Akkusativ (Wohin?/Wo?)", "A2", 88),
    (37, "Lokale Präpositionen: Wohin?", "A2", 90),
    (38, "Lokale Präpositionen: Wo?", "A2", 92),
    (39, "Lokale Präpositionen: Woher?", "A2", 94),
    (40, "Adjektivdeklination: Nominativ und Akkusativ", "A2", 98),
    (41, "Adjektivdeklination: Dativ", "A2", 100),
    (42, "Komparativ und Vergleichssätze", "A2", 102),
    (43, "Superlativ", "A2", 104),
    (44, "Hauptsätze verbinden (Position 0): und, aber, oder, denn", "A2", 108),
    (45, "Hauptsätze verbinden (Position 1): deshalb, sonst, dann, danach", "A2", 110),
    (46, "Nebensätze mit weil, wenn und dass", "A2", 112),
    (47, "Komposita (Wortbildung)", "A2", 116),
    (48, "Zusammengesetzte Verben", "A2", 118),
    (49, "Genusregeln", "A2", 120),
    (50, "Partikeln", "A2", 122),
    (51, "Wortbildung: -chen, -lein, -er, -in, -ung", "A2", 124),
    (52, "Negationswörter: nicht/nichts, noch nicht/nicht mehr", "A2", 126),
    (53, "Lokale Adverbien: Position und Direktion", "A2", 128),
    (54, "Präteritum (full system)", "B1", 130),
    (55, "Plusquamperfekt", "B1", 132),
    (56, "Reflexivpronomen im Akkusativ und Dativ", "B1", 134),
    (57, "Trennbare und untrennbare Verben", "B1", 136),
    (58, "Verben mit Präpositionen", "B1", 138),
    (59, "Präpositionaladverbien und -pronomen", "B1", 140),
    (60, "Konjunktiv 2: Formen", "B1", 142),
    (61, "Konjunktiv 2: Gebrauch", "B1", 144),
    (62, "Passiv", "B1", 146),
    (63, "Passiv in der Vergangenheit", "B1", 148),
    (64, "Vermutung und Zukunft mit Futur 1", "B1", 150),
    (65, "Funktionen von werden", "B1", 152),
    (66, "Das Verb lassen", "B1", 154),
    (67, "Positions- und Direktionsverben", "B1", 156),
    (68, "Genitiv", "B1", 160),
    (69, "n-Deklination", "B1", 162),
    (70, "Adjektive für Personen als Nomen", "B1", 164),
    (71, "Adjektive als neutrale Nomen", "B1", 166),
    (72, "Indirekte Fragen", "B1", 170),
    (73, "Infinitiv mit zu", "B1", 172),
    (74, "Infinitiv ohne zu", "B1", 174),
    (75, "Relativsätze 1", "B1", 176),
    (76, "Relativsätze 2", "B1", 178),
    (77, "Temporale Nebensätze mit wenn und als", "B1", 180),
    (78, "Temporale Nebensätze: während, bevor, nachdem, seit", "B1", 182),
    (79, "Finalsätze: um … zu und damit", "B1", 184),
    (80, "Doppelkonnektoren", "B1", 186),
    (81, "Vergleichssätze: je … desto", "B1", 188),
    (82, "Präpositionen mit Genitiv", "B1", 192),
    (83, "Temporale Präpositionen 2", "B1", 194),
    (84, "Adjektivdeklination mit und ohne Artikel", "B1", 196),
    (85, "Partizip 1 als Adjektiv", "B1", 198),
]

# B2-C1 units whose contents entry is tagged C1 (rest B2/B2-C1).
B2C1_C1 = {6, 7, 8, 17, 18, 19, 25, 27, 28, 29, 30, 31, 39, 42, 45, 46,
           61, 78, 82, 83, 84, 85, 86, 87, 88}

ASPEKTE_ONLY = [
    ("subjektive-modalverben", "Subjektive Modalverben (Vermutungen)", "B2/C1",
     "Aspekte neu, S. 9–11", ["p011.txt", "p012.txt"]),
    ("passiversatzformen", "Passiversatzformen", "B2",
     "Aspekte neu, S. 17", ["p018.txt"]),
    ("modalitaetsverben", "Modalitätsverben", "C1",
     "Aspekte neu, S. 19", ["p020.txt"]),
    ("partizipialgruppen", "Partizipialgruppen", "C1",
     "Aspekte neu, S. 46", ["p047.txt"]),
    ("weiterfuehrende-nebensaetze", "Weiterführende Nebensätze", "C1",
     "Aspekte neu, S. 56", ["p057.txt"]),
    ("nominal-und-verbalstil", "Nominal- und Verbalstil / Nominalisierung", "C1",
     "Aspekte neu, S. 61–67", ["p062.txt", "p063.txt", "p064.txt", "p065.txt", "p066.txt"]),
]


def read(path: Path, limit: int = 2200) -> str:
    text = path.read_text(encoding="utf-8", errors="ignore")
    text = re.sub(r"^# .*\n", "", text, count=1)  # drop work-file header
    return text.strip()[:limit].rstrip()


def main() -> int:
    a1 = (BOOKS / "authored" / "a1.md").read_text(encoding="utf-8")
    a2 = (BOOKS / "authored" / "a2.md").read_text(encoding="utf-8")
    b1 = (BOOKS / "authored" / "b1.md").read_text(encoding="utf-8")
    b2a = (BOOKS / "authored" / "b2c1a.md").read_text(encoding="utf-8")
    b2b = (BOOKS / "authored" / "b2c1b.md").read_text(encoding="utf-8")
    parts = [
        "# Deutsche Grammatik A1–C1 — Extrakt (Arbeitsdatei)\n",
        "Quellen (nur lokal, nicht versionieren): Grammatik aktiv A1–B1 "
        "(Cornelsen, 2. Aufl.), Grammatik aktiv B2–C1 (Cornelsen 2019), "
        "Aspekte neu Grammatik B1+ bis C1 (Klett-Langenscheidt).\n",
        "Status: Alle Themen A1 bis C1 sind ausgearbeitet (Regeln "
        "paraphrasiert, Beispiele gekürzt). Reihenfolge A1 → C1, innerhalb "
        "der Stufe nach Bucheinheiten; B2/C1-Themen verlinken auf ihre "
        "A1–B1-Gegenstücke.\n",
        a1.strip(),
        a2.strip(),
        b1.strip(),
        b2a.strip(),
        b2b.strip(),
    ]
    parts.append("\n# Anhang – Wortlisten\n")
    parts.append("\n## Unregelmäßige Verben u. a. (Grammatik aktiv A1–B1, Anhang, OCR)\n")
    parts.append(read(WORK / "a1-appendix.txt", 4000))
    parts.append("\n## Wortlisten B2–C1 (Grammatik aktiv B2–C1, Anhang)\n")
    parts.append(read(WORK / "b2c1-appendix.txt", 6000))
    OUT.write_text("\n".join(parts) + "\n", encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size // 1024} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
