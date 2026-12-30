#!/usr/bin/env python3
"""Assemble the single Markdown grammar notes file from authored/*.md."""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AUTHORED = ROOT / "WordBytes + Grammatik" / "authored"
OUT = ROOT / "WordBytes + Grammatik" / "grammar.md"
FILES = ["a1.md", "a2.md", "b1.md", "b2c1a.md", "b2c1b.md"]


def main() -> int:
    parts = [
        "# Deutsche Grammatik A1–C1\n",
        "Themen von A1 bis C1, nach Schwierigkeit geordnet; "
        "B2/C1-Themen verlinken auf ihre A1–B1-Gegenstücke.\n",
    ]
    for name in FILES:
        parts.append((AUTHORED / name).read_text(encoding="utf-8").strip())
    OUT.write_text("\n\n".join(parts) + "\n", encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size // 1024} KB)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
