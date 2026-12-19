# P0-13: RTL bubbles and Windows flag emoji

Spec: [#14](https://github.com/shahabzebare/switchloft/issues/14). Plan: §5.4 (emoji), §5.5 (RTL), §13 risk 3.

Two questions:
- Do mixed Arabic and English bubbles render correctly in both app directions?
- Which bundled font lets Windows draw country flags, and what does it cost?

## Results

- **Bubbles, in both directions.** Four golden images (light and dark, LTR and RTL) show every case of R1 with the app's real fonts:
  - sent bubbles on the end side and received ones on the start side;
  - each text in its own direction;
  - the time and ticks at the bubble's end.

  A widget test checks the sides and the time and ticks from rectangles, without images. The first images showed a mention inside right-to-left text with its `@` on the wrong side. This PR fixes that (finding 1).
- **Flags on Windows.** Noto Color Emoji's bitmap (CBDT) flags-only build is the emoji fallback on Windows, and only there. It adds **816,323 bytes** to the zipped Windows build. It's the provisional choice until the owner's Windows 10 and 11 check (R5, AC5). The vector (COLRv1) candidate is bundled too, for that check only.

## The goldens

`app/test/goldens/rtl_bubbles_test.dart` renders 16 bubbles. Each case appears once received and once sent:
- English;
- Arabic;
- Arabic with an English word;
- English with an Arabic word;
- Arabic with numbers, a URL and an `@number` mention;
- formatting markers inside Arabic;
- emoji with the Saudi, UK and Iraqi flags.

Two more are replies whose quote is in the other script.

The test loads the fonts from `app/assets/fonts/` (Inter, Noto Sans Arabic, JetBrains Mono, the flags font) and Material Icons for the ticks, with `FontLoader`.

| | LTR | RTL |
|---|---|---|
| Light | ![light, LTR](../../app/test/goldens/rtl_bubbles/light_ltr.png) | ![light, RTL](../../app/test/goldens/rtl_bubbles/light_rtl.png) |
| Dark | ![dark, LTR](../../app/test/goldens/rtl_bubbles/dark_ltr.png) | ![dark, RTL](../../app/test/goldens/rtl_bubbles/dark_rtl.png) |

- **Linux only.** Text renders differently on each OS, so the images are made and compared on Linux. The test is tagged `golden` and runs only on Linux (`@TestOn('linux')`). CI's Linux job compares the images. CI's manual run with `update_goldens` makes them (`--update-goldens`) and uploads them as the `switchloft-goldens-<commit>` artifact; until M1-18 (#38), **Actions → Spike builds** did.
- **The Windows emoji path.** The test takes that path (R4), so the bundled font draws the flags.
- **Other emoji are boxes.** The test renderer has no system emoji font; in the app, the system font draws them on every OS.
- **Times are in UTC,** the time zone of CI's runners.

## Choosing the flags font (R5)

Windows' own emoji font, Segoe UI Emoji, has no country flags: it draws a flag as two letters. A bundled font only needs the flags. Every other emoji keeps the system font, as on macOS and Linux.

All three candidates are from upstream's release `v2026-09-24-unicode18_0` (version 2.057), under the SIL OFL 1.1. The two flags-only builds cover the same 36 code points: the 26 regional indicator letters that pair into country flags, and 10 private-use code points of Google's. The full font has 1,508. Subdivision flags such as England's (a black flag followed by tag characters) aren't in the flags-only builds, so on Windows they stay as Windows draws them.

| Candidate | Format | File | In the zipped Windows build | Drawn in color by Flutter 3.50.1 on Windows |
|---|---|---|---|---|
| `Noto-COLRv1.ttf`, all emoji | vector (COLRv1) | 5,038,236 bytes | not bundled (about 2.85 MB compressed) | Same format as the row below |
| `Noto-COLRv1-flags.ttf`, the one above cut to flags only | vector (COLRv1) | 1,983,720 bytes | 1,062,465 bytes | **Owner's check (AC5).** Expected on Windows 11 only |
| `NotoColorEmoji-flagsonly.ttf` | bitmap (CBDT) | 872,100 bytes | 816,323 bytes | **Owner's check (AC5).** Expected on Windows 10 and 11 |

**The choice: the bitmap flags-only build,** until the Windows check:
- **Smallest:** it adds 816 KB to the zipped build, against 1.06 MB for the vector flags.
- **Most likely to draw on both Windows versions:**
  - As far as I know, Flutter on Windows reads bundled fonts through DirectWrite.
  - DirectWrite draws bitmap color glyphs (CBDT) on Windows 10 and 11.
  - COLRv1's paint layers need the paint support that came with Windows 11.
  - That's from what I know of DirectWrite, not something tested here. **The owner's screenshots on Windows 10 and 11 decide.**
- **If both draw in color on both versions,** the vector font is the better one: it stays sharp at any size, where bitmaps are scaled. Either way, the font not chosen comes out (#58).

The **Spikes → Emoji flags (P0-13)** page draws the same flags three ways for that check: with the system font only, with the bitmap font, and with the vector font.

**Where the fonts come from.** `tools/fonts/build_emoji_flags.py` downloads both files from the pinned upstream tag, checks their SHA-256, and makes the vector subset with fontTools 4.60.2.

Google Fonts' `NotoColorEmoji-Regular.ttf` (25 MB) wasn't used. It is the COLRv1 font with an SVG table added, and its upstream build isn't public (its `upstream_info.md`).

## Size (R6)

- **Bytes added to the zipped Windows release build:** measured from the entries of the `switchloft-spike-windows-4fe9dbc` artifact ([spike build run 46274045378](https://github.com/shahabzebare/switchloft/actions/runs/46274045378); the whole zip is 16,911,371 bytes). The fonts didn't change after that run.
  - The bitmap font: 816,323 bytes, as the fallback.
  - The vector font: 1,062,465 bytes, for the spike page only.
  - The font manifest grows by a few bytes.
- **Also in the macOS and Linux builds: yes.**
  - In Flutter 3.50.1, entries under `fonts:` in `pubspec.yaml` have no per-platform option, so every build bundles both fonts. The Linux artifact of the same run has both, at the same compressed sizes.
  - Entries under `assets:` do have one (`platforms: [windows]`).
  - So #58 can ship the flags font as a Windows-only asset and register it with `FontLoader` at startup, and macOS and Linux builds drop it.

## Findings

### 1. A mention in right-to-left text showed its `@` on the wrong side (fixed)

**What the first images showed:** "… مع @22222222202" displayed as `22222222202@`. The `@` is a neutral character, so it took the right-to-left paragraph's direction and landed on the other side of the digits. URLs and plain numbers were fine.

**The fix, in this PR:**
- `format_spans.dart` wraps every mention in a left-to-right isolate (U+2066 … U+2069).
- A `TextPainter` test lays out "مع @123456" right to left and checks the `@` stays left of the digits.
- Isolate characters would be copied with a selection, so the selection spike's copy paths drop them. A test checks a copied mention in both modes.

**Still open, for #74:**
- **Quote previews** draw their text plain, without the formatter, so a mention inside a quote isn't isolated yet.
- **Phone numbers** written as plain text, such as `+964 770 …`, aren't either.

### 2. A golden test needs a `Material` above its text

Without a `Material` (or `Scaffold`) above it, `Text` gets Flutter's debug fallback style: yellow double underlines. The first Linux run drew every bubble that way, and its images weren't committed. #38's golden harness should give every golden a `Material`.

### 3. The time label is in local time

`_TimeLabel` formats the message time in the machine's time zone, so goldens depend on where they're made. CI's runners are in UTC. #74's time formatting should take a clock and zone that tests can set.

## Needs the owner

- **An Arabic reader:** review the four golden images: shaping, word order, bubble side, and where the time and ticks sit. Approve them, or list the wrong cases in the PR. The mention case was wrong in the first images and is fixed (finding 1).
- **Windows 10 and Windows 11 (AC5):**
  1. Download `switchloft-spike-windows-20fc5e6` from [spike build run 46280325059](https://github.com/shahabzebare/switchloft/actions/runs/46280325059) (kept for 14 days), or run **Actions → Spike builds** on the branch again.
  2. Open **Spikes → Emoji flags (P0-13)**, and take a screenshot.
  3. Say which rows show color flags.
  4. A screenshot of the thread spike with a flag message would help too.

## How to run it

- **Fonts:** `python3 -m venv .venv && .venv/bin/pip install 'fonttools==4.60.2'`, then `.venv/bin/python -I tools/fonts/build_emoji_flags.py <empty-download-dir>`.
- **Goldens:**
  1. `gh workflow run ci.yml --ref <branch> -f update_goldens=true`, or **Actions → CI → Run workflow** on the branch with `update_goldens` ticked.
  2. Download the `switchloft-goldens-<commit>` artifact.
  3. Unzip it into `app/test/`: its `goldens/rtl_bubbles/` folder holds these images.
  4. That run's `ci-ok` fails on purpose, because it checks nothing. Push the images, or re-run the pull request's CI, for a green one.
- **The flags page:** `just run`, or a spike build, then **Spikes → Emoji flags (P0-13)**.
