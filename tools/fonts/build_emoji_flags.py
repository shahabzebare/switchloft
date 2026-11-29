"""Build the flag emoji fonts bundled in app/assets/fonts/NotoColorEmoji/
(spec P0-13, R4 and R5) from a pinned Noto Color Emoji release.

- NotoColorEmoji-flagsonly.ttf: upstream's bitmap (CBDT) flags-only build,
  copied as it is.
- Noto-COLRv1-flags.ttf: upstream's vector (COLRv1) font, cut down with
  fontTools' subsetter to upstream's flags-only code points (the regional
  indicators, and 10 private-use code points). Every layout feature is
  kept, so the GSUB ligatures that turn regional indicator pairs into
  flags survive.
- OFL.txt: upstream's licence (SIL OFL 1.1).

Usage (from the repo root):
    python3 -m venv .venv && .venv/bin/pip install 'fonttools==4.60.2'
    .venv/bin/python -I tools/fonts/build_emoji_flags.py <empty-download-dir>
"""

import hashlib
import os
import shutil
import sys
import urllib.request

from fontTools import subset

# googlefonts/noto-emoji tag "2D - v2.057", commit e20cbc2bbec1926686be9f9bee7d1d2cfa1fea0e
TAG = "v2026-09-24-unicode18_0"
BASE = f"https://raw.githubusercontent.com/googlefonts/noto-emoji/{TAG}"
OUT = os.path.join(os.path.dirname(__file__), "..", "..", "app", "assets", "fonts", "NotoColorEmoji")

# upstream path -> sha256
SOURCES = {
    "2D/fonts/Noto-COLRv1.ttf": "b8e25ea68db82f9e4d0aee921f4420be2be39887bd5c893a2ad98710531f9d0c",
    "2D/fonts/NotoColorEmoji-flagsonly.ttf": "6d3b266ee9631119cd6fea9eea7ea2226874a441532e18908c5b839322f3c5dd",
    "2D/fonts/LICENSE": "6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2",
    "flags-only-unicodes.txt": "972c45b65245605cfb828c7730e2c8ee8ade5494e09c5fd3e83f14808ecd0997",
}


def fetch(path: str, sha256: str, download_dir: str) -> str:
    """Downloads path from the pinned tag (or reuses an earlier download) and
    checks its hash."""
    dest = os.path.join(download_dir, os.path.basename(path))
    if not (os.path.exists(dest) and os.path.getsize(dest) > 0):
        with urllib.request.urlopen(f"{BASE}/{path}", timeout=300) as r, open(dest, "wb") as f:
            shutil.copyfileobj(r, f)
    with open(dest, "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    if digest != sha256:
        sys.exit(f"{path}: sha256 {digest}, expected {sha256}")
    return dest


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    download_dir = sys.argv[1]
    os.makedirs(download_dir, exist_ok=True)
    files = {path: fetch(path, sha, download_dir) for path, sha in SOURCES.items()}
    os.makedirs(OUT, exist_ok=True)

    subset.main([
        files["2D/fonts/Noto-COLRv1.ttf"],
        f"--unicodes-file={files['flags-only-unicodes.txt']}",
        "--layout-features=*",
        f"--output-file={os.path.join(OUT, 'Noto-COLRv1-flags.ttf')}",
    ])
    shutil.copy(files["2D/fonts/NotoColorEmoji-flagsonly.ttf"], OUT)
    shutil.copy(files["2D/fonts/LICENSE"], os.path.join(OUT, "OFL.txt"))
    for name in sorted(os.listdir(OUT)):
        with open(os.path.join(OUT, name), "rb") as f:
            data = f.read()
        print(f"{name}: {len(data)} bytes, sha256 {hashlib.sha256(data).hexdigest()}")


if __name__ == "__main__":
    main()
