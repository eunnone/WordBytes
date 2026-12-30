#!/usr/bin/env python3
"""Extract grammar rule text from the three local grammar books.

Outputs intermediate per-topic text files under
``WordBytes + Grammatik/extract_work/`` (private, gitignored). This is a
working step only: the curated single-file notes are authored from these
extracts afterwards.

Subcommands:
  b2c1      Grammatik aktiv B2-C1 (born-digital text): one file per unit,
            from the unit heading page up to the UEBUNGEN marker, plus the
            appendix text (wordlists) as one file.
  aspekte   Aspekte neu B1+ bis C1: every content page as its own file plus
            an index marking likely rule pages (pages whose header carries
            a CEFR chapter code such as B2K8M3).
  a1        Grammatik aktiv A1-B1 (scanned): OCR (tesseract, deu) of the
            top rule-box region of each unit opening page, plus the
            appendix pages 255-261 (book pagination).
"""

import argparse
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BOOKS = ROOT / "WordBytes + Grammatik"
WORK = BOOKS / "extract_work"

GA_A1 = BOOKS / "Grammatik aktiv A1-B1 [2. aktualisierte Ausgabe].pdf"
GA_B2C1 = BOOKS / "Grammatik aktiv  B2C1 - Üben, Hören, Sprechen by Friederike Jin.pdf"
ASPEKTE = BOOKS / "Aspekte neu Grammatik B1+ bis C1.pdf"


def clean(text: str) -> str:
    text = text.replace("\u00ad", "")  # soft hyphen
    text = re.sub(r"(\w)-\n(\w)", r"\1\2", text)  # de-hyphenate line breaks
    text = re.sub(r"[ \t]+", " ", text)
    text = re.sub(r"\n{3,}", "\n\n", text)
    return text.strip()


def lines_of(text: str) -> list[str]:
    return [ln.strip() for ln in text.splitlines() if ln.strip()]


# ---------------------------------------------------------------- B2-C1 --

# Unit titles transcribed from the printed contents (PDF pp. 7-14).
B2C1_TITLES = [
    "Verbposition in einfachen Sätzen", "Verbposition in Satzverbindungen",
    "Position von Dativ- und Akkusativobjekt", "Position der Angaben im Satz",
    "Informationen direkt zum Verb", "Position von nicht",
    "Position von auch und Fokuspartikeln", "Informationsverteilung im Satz",
    "Konjunktiv 2 der Gegenwart: Formen", "Konjunktiv 2 der Vergangenheit",
    "Höflichkeit, Vorschläge, Ratschläge und Vorwürfe",
    "Wünsche, irreale Wünsche und irreale Bedingungen",
    "Irreale Vergleiche und irreale Folgen", "Passiv in allen Zeiten",
    "Passiv mit Modalverben", "Alternativen zum Passiv",
    "Formen mit Passivbedeutung", "Passivsätze ohne Subjekt",
    "Wann ist Passiv möglich, wann nicht?", "Wechselpräpositionen",
    "Oft gebrauchte lokale Präpositionen", "Weitere lokale Präpositionen",
    "Die wichtigsten temporalen Präpositionen", "Weitere temporale Präpositionen",
    "Kausale Präpositionen", "Präpositionen der Redewiedergabe",
    "Präpositionen mit verschiedenen Positionen", "„Sprechende“ Präpositionen",
    "Bedeutungen von in, an, auf, über, unter, vor",
    "Bedeutungen von um, bei, von, nach, aus, mit, zu",
    "Verben mit Nominativ, Akkusativ und Dativ", "Verben mit Genitiv",
    "Verben, Nomen und Adjektive mit Präpositionen",
    "festen Präpositionen mit Akkusativ", "festen Präpositionen mit Dativ",
    "Bildung der Vergangenheitszeiten", "Besondere Perfektformen",
    "Gebrauch von Zeiten der Vergangenheit", "Vermutung und Zukunft mit dem Futur",
    "Überblick über die Zeiten im Deutschen", "Modalverben in der Grundbedeutung",
    "Vermutungen über die Gegenwart", "Vermutungen über die Vergangenheit",
    "Das Verb lassen", "Trennbare und untrennbare Verben 1",
    "Trennbare und untrennbare Verben 2", "Genusregeln", "Artikelgebrauch",
    "Genitiv", "n-Deklination", "Drei Deklinationen",
    "Deklination der Indefinit- und Possessivpronomen",
    "Indefinitpronomen für Menschen", "Indefinitpronomen für Menschen und Dinge",
    "Adjektivdeklination", "Artikelwörter und Adjektivdeklination",
    "Komparation", "Partizip I und II als Adjektiv",
    "Indirekte Rede und Konjunktiv 1", "Indirekte Rede – Vergangenheit",
    "Wiedergabe von Aufforderungen, Gerüchten und Selbstaussagen",
    "Temporale Nebensätze", "Kausale und konzessive Nebensätze",
    "Konsekutive Nebensätze", "Konditionale und adversative Nebensätze",
    "Modale Nebensätze", "Infinitiv mit und ohne zu",
    "Nebensatz mit dass und Infinitiv mit zu",
    "Finale und modale Infinitiv- und Nebensätze",
    "Relativpronomen im Nominativ, Akkusativ und Dativ",
    "Relativpronomen im Genitiv", "Relativpronomen mit w- und als",
    "Doppelkonnektoren", "Negationswörter", "Irgend", "Position und Direktion",
    "Es", "Funktionsverbgefüge 1", "Funktionsverbgefüge 2", "Wörter mit da-",
    "Modalpartikeln", "Nominalisierung", "Links- und Rechtsattribute",
    "Präposition – Adverb – Konnektor 1", "Präposition – Adverb – Konnektor 2",
    "Präposition – Adverb – Konnektor 3", "Kommaregeln",
    "Besondere Formen der mündlichen Sprache",
]


def b2c1_units(doc) -> list[dict]:
    """Unit start pages: the unit number and its printed title both appear
    in the first lines (exercise pages repeat the number but not the title)."""
    units = []
    for idx in range(16, 520):
        lines = lines_of(doc[idx].get_text())
        if len(lines) < 3:
            continue
        head = " ".join(lines[:4])
        for num, title in enumerate(B2C1_TITLES, start=1):
            if num <= len(units):
                continue
            if re.search(rf"\b{num}\b", " ".join(lines[:2])) and title[:28] in head:
                units.append({"num": num, "pdf_page": idx + 1, "head": lines[1:4]})
                break
    # Fallback for wrapped titles: distinctive prefix in the first lines,
    # searched only between the neighbouring detected units.
    have = {u["num"] for u in units}
    for num, title in enumerate(B2C1_TITLES, start=1):
        if num in have:
            continue
        lo = max((u["pdf_page"] for u in units if u["num"] < num), default=16)
        hi = min((u["pdf_page"] for u in units if u["num"] > num), default=520)
        for idx in range(lo, hi):
            lines = lines_of(doc[idx].get_text())
            if title[:24] in " ".join(lines[:6]):
                units.append({"num": num, "pdf_page": idx + 1, "head": lines[:3]})
                have.add(num)
                break
    units.sort(key=lambda u: u["num"])
    # De-duplicate (a fallback hit can shadow a real one for short titles
    # like 'Genitiv' or 'Es'); keep the earliest page per number.
    seen, out = set(), []
    for u in units:
        if u["num"] not in seen:
            seen.add(u["num"])
            out.append(u)
    return out


def extract_b2c1() -> None:
    import pymupdf

    doc = pymupdf.open(GA_B2C1)
    out = WORK / "b2c1"
    out.mkdir(parents=True, exist_ok=True)
    units = b2c1_units(doc)
    print(f"B2-C1 units detected: {len(units)}")
    for u in units:
        print(f"  {u['num']:>2}  pdf p.{u['pdf_page']:>3}  {' / '.join(u['head'])[:90]}")

    written = []
    for pos, u in enumerate(units):
        start = u["pdf_page"] - 1
        end = units[pos + 1]["pdf_page"] - 1 if pos + 1 < len(units) else len(doc)
        chunks = []
        for idx in range(start, end):
            text = doc[idx].get_text()
            if "ÜBUNGEN" in text:
                text = text.split("ÜBUNGEN")[0]
                chunks.append(text)
                break
            chunks.append(text)
        body = clean("\n".join(chunks))
        fname = out / f"unit-{u['num']:02d}.txt"
        fname.write_text(
            f"# Grammatik aktiv B2-C1, Einheit {u['num']} (PDF S. {u['pdf_page']})\n"
            f"# Kopfzeilen: {' / '.join(u['head'])}\n\n{body}\n",
            encoding="utf-8")
        written.append(fname)
    print(f"wrote {len(written)} unit files to {out}")

    # Appendix wordlists: from the 'Schema für die Wortpositionen' page
    # until the Loesungen section.
    app_start = next(i for i in range(400, len(doc))
                     if "Schema für die Wortpositionen" in doc[i].get_text())
    app_end = next(i for i in range(app_start, len(doc))
                   if doc[i].get_text().strip().startswith("Lösungen"))
    text = clean("\n".join(doc[i].get_text() for i in range(app_start, app_end)))
    (WORK / "b2c1-appendix.txt").write_text(
        f"# Grammatik aktiv B2-C1 Anhang (PDF S. {app_start + 1}-{app_end})\n\n{text}\n",
        encoding="utf-8")
    print(f"appendix: PDF pp. {app_start + 1}-{app_end} -> b2c1-appendix.txt")


# -------------------------------------------------------------- Aspekte --

def extract_aspekte() -> None:
    import pymupdf

    doc = pymupdf.open(ASPEKTE)
    out = WORK / "aspekte"
    out.mkdir(parents=True, exist_ok=True)
    code = re.compile(r"\b(B1\+|B1plus|B2|C1)\s*K\d")
    index = []
    for idx in range(5, 74):  # printed pp. 5-65 (content), skip Loesungen etc.
        text = doc[idx].get_text()
        head = lines_of(text)[:2]
        is_rule = bool(code.search(text))
        (out / f"p{idx + 1:03d}.txt").write_text(clean(text), encoding="utf-8")
        index.append(f"pdf p.{idx + 1:>2}  {'RULE?' if is_rule else '     '}  "
                     f"{' | '.join(head)[:90]}")
    (out / "index.txt").write_text("\n".join(index) + "\n", encoding="utf-8")
    print("\n".join(index))


# ----------------------------------------------------------------- A1-B1 --

# Unit opening pages (printed book pagination) from the printed contents:
# every unit starts on an even page; PDF index = book page - 5 (verified:
# book p. 10 is PDF page 6).
GA_A1_OPENINGS = list(range(10, 200, 2))


def ocr_image(png_path: Path) -> str:
    r = subprocess.run(["tesseract", str(png_path), "stdout", "-l", "deu",
                        "--psm", "6"], capture_output=True, text=True)
    return r.stdout


def extract_a1(top_frac: float = 0.58) -> None:
    import pymupdf

    doc = pymupdf.open(GA_A1)
    out = WORK / "a1"
    out.mkdir(parents=True, exist_ok=True)
    units = [10, 12, 14, 16, 18, 20, 22, 24, 26, 30, 32, 34, 36, 40, 42, 44,
             46, 48, 50, 52, 54, 56, 58, 60, 64, 66, 68, 70, 72, 74, 76, 80,
             82, 84, 86, 88, 90, 92, 94, 98, 100, 102, 104, 108, 110, 112,
             116, 118, 120, 122, 124, 126, 128, 130, 132, 134, 136, 138, 140,
             142, 144, 146, 148, 150, 152, 154, 156, 160, 162, 164, 166, 170,
             172, 174, 176, 178, 180, 182, 184, 186, 188, 192, 194, 196, 198]
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        for n, book_page in enumerate(units, start=1):
            page = doc[book_page - 5]
            clip = pymupdf.Rect(page.rect.x0, page.rect.y0,
                                page.rect.x1, page.rect.y0 + page.rect.height * top_frac)
            png = tmp / f"a1-{n:02d}.png"
            page.get_pixmap(dpi=300, clip=clip).save(str(png))
            text = clean(ocr_image(png))
            (out / f"unit-{n:02d}-p{book_page}.txt").write_text(
                f"# Grammatik aktiv A1-B1, Einheit {n} (Buch S. {book_page}), OCR-Auszug\n\n{text}\n",
                encoding="utf-8")
            print(f"unit {n:>2} book p.{book_page}: {len(text)} chars")
        # Appendix: irregular verbs etc., book pp. 255-261, full pages.
        app = []
        for book_page in range(255, 262):
            if book_page - 5 >= len(doc):
                break
            page = doc[book_page - 5]
            png = tmp / f"app-{book_page}.png"
            page.get_pixmap(dpi=300).save(str(png))
            app.append(f"--- Buch S. {book_page} ---\n{clean(ocr_image(png))}")
        (WORK / "a1-appendix.txt").write_text("\n\n".join(app) + "\n", encoding="utf-8")
        print("appendix -> a1-appendix.txt")


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("cmd", choices=["b2c1", "aspekte", "a1"])
    args = ap.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)
    {"b2c1": extract_b2c1, "aspekte": extract_aspekte, "a1": extract_a1}[args.cmd]()
    return 0


if __name__ == "__main__":
    sys.exit(main())
