"""Build the static font files bundled in app/assets/fonts/ (spec P0-04, R5).

Downloads the variable fonts and their OFL licenses from google/fonts at a pinned
commit, cuts static instances with fontTools, and prints NOTICE rows.

Usage (from the repo root):
    python3 -m venv .venv && .venv/bin/pip install fonttools
    .venv/bin/python -I tools/fonts/build_fonts.py <empty-download-dir>
"""

import os
import shutil
import sys
import urllib.parse
import urllib.request

from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

GOOGLE_FONTS_COMMIT = "5026800714d07231937d92eb4cceabf06e05d74e"
BASE = f"https://raw.githubusercontent.com/google/fonts/{GOOGLE_FONTS_COMMIT}/ofl"
OUT = os.path.join(os.path.dirname(__file__), "..", "..", "app", "assets", "fonts")

# family in pubspec -> (upstream dir, variable file, {weight: extra axis pins})
FAMILIES = {
    "Inter": ("inter", "Inter[opsz,wght].ttf", {400: {"opsz": 14}, 500: {"opsz": 14}, 600: {"opsz": 14}, 700: {"opsz": 14}}),
    "NotoSansArabic": ("notosansarabic", "NotoSansArabic[wdth,wght].ttf", {400: {"wdth": 100}, 500: {"wdth": 100}, 700: {"wdth": 100}}),
    "JetBrainsMono": ("jetbrainsmono", "JetBrainsMono[wght].ttf", {400: {}}),
    "BricolageGrotesque": ("bricolagegrotesque", "BricolageGrotesque[opsz,wdth,wght].ttf", {800: {"opsz": 96, "wdth": 100}}),
}
WEIGHT_NAMES = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold", 800: "ExtraBold"}


def fetch(url: str, dest: str) -> None:
    """Download url to dest. A file already in the download dir is reused, so a
    slow or flaky network can pre-fetch with `curl -C - --retry` first."""
    if os.path.exists(dest) and os.path.getsize(dest) > 0:
        return
    with urllib.request.urlopen(url, timeout=300) as r, open(dest, "wb") as f:
        shutil.copyfileobj(r, f)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    dl = sys.argv[1]
    os.makedirs(dl, exist_ok=True)
    rows, total = [], 0
    for family, (upstream, var_file, weights) in FAMILIES.items():
        src = os.path.join(dl, var_file)
        fetch(f"{BASE}/{upstream}/{urllib.parse.quote(var_file)}", src)
        out_dir = os.path.join(OUT, family)
        os.makedirs(out_dir, exist_ok=True)
        fetch(f"{BASE}/{upstream}/OFL.txt", os.path.join(out_dir, "OFL.txt"))
        version = TTFont(src)["name"].getDebugName(5)
        for weight, pins in weights.items():
            font = instancer.instantiateVariableFont(TTFont(src), {"wght": weight, **pins})
            path = os.path.join(out_dir, f"{family}-{WEIGHT_NAMES[weight]}.ttf")
            font.save(path)
            total += os.path.getsize(path)
        rows.append(
            f"| {family} ({', '.join(str(w) for w in weights)}) | {version} | SIL OFL 1.1 | bundled "
            f"| https://github.com/google/fonts/tree/{GOOGLE_FONTS_COMMIT}/ofl/{upstream} |"
        )
    print("\n".join(rows))
    print(f"total size: {total / 1024 / 1024:.2f} MB")


if __name__ == "__main__":
    main()
