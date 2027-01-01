# Switchloft brand

**Switchloft**, desktop client for WAHA.
Tagline: **All your sessions under one roof.**

The name joins *switch* (move between every number you run) and *loft* (where carrier pigeons live: one home for all your messages).

![Switchloft logo](logo/switchloft-logo.png)

## Files

| File | Use |
|---|---|
| `logo/switchloft-logo.svg` / `.png` | Main logo on light backgrounds |
| `logo/switchloft-logo-dark.svg` / `.png` | Main logo on dark backgrounds |
| `logo/switchloft-logo-white.svg` | One-color white, on photos or a green background |
| `logo/switchloft-mark.svg` | Mark alone, teal green (favicons, avatars, small spaces) |
| `logo/switchloft-mark-dark.svg` | Mark alone on dark backgrounds |
| `logo/switchloft-mark-white.svg`, `-black.svg` | One-color mark |
| `logo/switchloft-wordmark*.svg` | Name alone (rarely needed) |
| `icon/switchloft-icon.svg` | App icon master, 1024 px, full bleed (Windows, Linux) |
| `icon/switchloft-icon-macos.svg` | App icon on Apple's grid, with margin and shadow |
| `icon/png/switchloft-{16…1024}.png` | App icon PNGs (Linux, Flutter assets, web) |
| `icon/switchloft.icns` | macOS app icon |
| `icon/switchloft.ico` | Windows app icon (16–256 px) |
| `social/switchloft-social.png` | GitHub social preview, 1280 × 640 |

All logos are plain vector shapes with the text converted to outlines, so they don't need any font installed.

## The mark

A speech bubble with a loft roof, cut through by two switch arrows: switching between numbers under one roof. The arrows are real cut-outs, so the background shows through.

## Color

Switchloft uses WhatsApp-style greens, so it feels familiar to anyone who uses WhatsApp every day.

| Name | Hex | Use |
|---|---|---|
| Green | `#25D366` | Brand color: the app icon's mark, and the mark on dark backgrounds |
| Teal green | `#00A884` | The mark on light backgrounds; the accent in the dark theme |
| Deep teal | `#008069` | Buttons and links in the light theme (white text on it passes WCAG AA) |
| Ink | `#111B21` | Wordmark and text on light backgrounds |
| Mist | `#F0F2F5` | Light backgrounds |
| Night | `#0B141A` | Dark backgrounds |
| Icon tile | `#134A3F` → `#0A231E` | The app icon's dark green background (top to bottom) |

In the app, sent messages use `#D9FDD3` (light theme) and `#005C4B` (dark theme), and the chat background is `#EFEAE2` (light) and `#0B141A` (dark).

Text on a message bubble reaches WCAG AA, 4.5:1, against its bubble. Where the palette's color doesn't, the bubble has its own:

| Use | Light, received | Light, sent | Dark, received | Dark, sent |
|---|---|---|---|---|
| Links | `#0275A8` | `#0275A8` | `#53BDEB` | `#81CFF0` |
| Mentions, and a quote's sender | `#006B58` | `#006B58` | `#06CF9C` | `#8DE3C9` |
| Time, "Edited", a quote's text | `#3B4A54` | `#3B4A54` | `#AEBAC1` | `#CCD3D8` |
| The mark of a message that failed to send | `#BE2F2F` | `#BE2F2F` | `#F27474` | `#F8B4B4` |

In groups, a sender's name takes one of eight colors: red, orange, amber, olive, blue, indigo, violet and pink (`#D04339` `#B05F2A` `#917022` `#49831F` `#2A7AB3` `#6262DA` `#AE42D2` `#D03688` light; `#DD746D` `#D37D43` `#B68C2B` `#5BA427` `#4699D4` `#8A8AE3` `#C372DE` `#DD6DA8` dark). Like the session colors, none is a teal green.

The six session colors (indigo, magenta, orange, ocean, violet, olive) tell numbers apart. None of them is a teal green, so they never clash with the brand color.

**The app icon is a dark green tile with a green mark.** Never put a white bubble on a bright green square: at taskbar size that looks like WhatsApp's own icon, and people who run both apps couldn't tell them apart.

## Type

| Role | Font | License |
|---|---|---|
| Wordmark and headings | Bricolage Grotesque, ExtraBold (800) | SIL OFL 1.1 |
| Interface and body text | Inter | SIL OFL 1.1 |
| Arabic script in the interface | Readex Pro (fallback: Noto Sans Arabic) | SIL OFL 1.1 |
| IDs, JSON, code | JetBrains Mono | SIL OFL 1.1 |

## Rules
- **Clear space:** keep space around the logo equal to the height of the mark's arrows block (about ⅓ of the mark's height).
- **Minimum size:**
  - full logo: 96 px wide on screen
  - mark: 16 px (the app icon is tuned for 16 px)
- **Don't** stretch, rotate, recolor, outline or add effects to the logo, or put the mark inside another shape (the app icon is the only exception).
- **Full name:** *Switchloft, desktop client for WAHA* the first time, then *Switchloft*. Use the same English name in every language, Arabic included. Don't translate it.
- **Never** use the WhatsApp logo or its phone glyph, never put "WhatsApp" in the name, and never call the app "official".

## Disclaimer (use in README, website and About screen)

> Switchloft is an independent open-source project. It is not affiliated with, endorsed by or sponsored by WhatsApp, Meta or devlike.pro. WhatsApp is a trademark of Meta Platforms, Inc.

## Rebuilding the files

The sources are in [`tools/brand/`](../tools/brand/):

| Script | What it does |
|---|---|
| `wordmark.py` | Shapes "Switchloft" in Bricolage Grotesque 800 with kerning, using fontTools and uharfbuzz, and writes the outlines to `wordmark.json` |
| `brand.py` | Builds every SVG from `wordmark.json`, the mark geometry and the colors at the top of the file. Set `TILE_TOP`, `TILE_BOT` and `ICON_MARK` to try other icon colors without editing it |

```sh
python3 -m venv .venv && .venv/bin/pip install fonttools uharfbuzz
.venv/bin/python tools/brand/wordmark.py BricolageGrotesque.ttf /tmp/bg-800.ttf Switchloft -0.02 > tools/brand/wordmark.json
python3 tools/brand/brand.py tools/brand/wordmark.json brand
```

The PNG, `.icns` and `.ico` files were exported on macOS from the SVG masters, using `qlmanage`, `sips` and `iconutil`.
