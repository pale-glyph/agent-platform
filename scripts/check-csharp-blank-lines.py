#!/usr/bin/env python3
"""Check C# files for more than one consecutive blank line."""

from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parent.parent
EXCLUDED = {".git", "bin", "obj", "node_modules"}


def main() -> int:
    violations = 0
    for path in sorted(ROOT.rglob("*.cs")):
        if any(part in EXCLUDED for part in path.relative_to(ROOT).parts):
            continue
        previous_blank = False
        for number, line in enumerate(path.read_text(encoding="utf-8-sig").splitlines(), 1):
            blank = not line.strip()
            if blank and previous_blank:
                print(f"{path.relative_to(ROOT)}:{number}: more than one consecutive blank line")
                violations += 1
            previous_blank = blank
    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
