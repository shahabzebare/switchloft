> **Superseded on 2026-11-26.** The project chose **Flutter + Rust core (flutter_rust_bridge)** instead of Tauri. See [`../IMPLEMENTATION_PLAN.md`](../IMPLEMENTATION_PLAN.md) §0. This file is kept for the comparison data.

# WAHA Desktop: tech stack research

> Research slice: picking the desktop UI stack and architecture.
> Date: 2026-11-26. Versions were checked live against crates.io, npm, the Go module proxy and GitHub on that day.
> Every number below has a source. Benchmarks from different sources use **different methods** (RSS, PSS, private working set, macOS footprint, peak vs idle), so they can't be compared across sources. Compare rows within one source only.

---

## 1. Decision (TL;DR)

| | |
|---|---|
| **Recommendation** | **Tauri 2.12 (Rust core) + Svelte 5 + TypeScript UI**. All networking, sync, storage, media, crypto and OS integration runs in Rust. The system webview only paints the UI. |
| **Runner-up** | **Wails v3.1 (Go) + the same Svelte 5 UI.** It has the same UI capabilities and the same webview memory cost, with a Go backend. It only became stable on 2026-10-26, and the owner prefers Rust. |
| **Native watch-list** | **GPUI + gpui-component** is the fastest and lightest stack measured (about 19–25 MB private working set on Windows). It is blocked today by RTL text (zed#31102 is still open, and RTL PRs are in flight in Nov 2026), and it has no media playback. The design keeps `waha-core` independent of the UI so a native shell can be added later. |
| **Rejected for this app** | Slint (no RTL layout mirroring, `Text` isn't selectable, no external drag-drop yet, no video), iced/egui (RTL and a11y incomplete), Fyne (no RTL at all, issue open since 2019), Dioxus Native/Blitz, Xilem, Makepad, Freya (experimental or niche), Electron (only the baseline to beat). |

**Why, in one paragraph.** This app is basically WhatsApp Desktop for WAHA. Its hardest needs are **text and media**: Arabic, Persian, Kurdish and Hebrew bidi with mixed LTR runs, IME, color emoji and an emoji picker, selectable rich text with links and mentions, and image/video/GIF/WebP sticker/voice playback. The system webview gives all of these, battle-tested, on all three OSes for free. In Nov 2026 no pure-Rust or Go native toolkit covers all of them. The fastest native toolkits, GPUI and Slint, still have open RTL issues, so we would end up building a text engine and a media player ourselves. Tauri still lets the owner reach "very fast": Rust owns everything heavy (WebSocket, REST, SQLite, media cache, voice encoding), the UI renders only a virtualized window of data, and published numbers put Tauri at **~3–10× less memory than Electron and ~10× less than WhatsApp's own WebView2 client**.

---

## 2. What the app needs (weighted)

| Requirement | Weight | Why it's hard |
|---|---|---|
| RTL and bidi (ar/fa/ckb/he) with mixed LTR, plus RTL layout mirroring | **Must** | Most GPU-native Rust toolkits still have open RTL issues (see §5) |
| Color emoji, emoji picker, IME (CJK, Arabic keyboards, dead keys) | **Must** | Needs color font formats (COLR/CBDT/sbix) and platform IME integration |
| Virtualized message list, 10k+ messages, variable heights, reverse (chat) scroll, smooth 60–120 fps | **Must** | Variable height, prepending without scroll jumps |
| Selectable and copyable rich text (WhatsApp markdown, links, @mentions) | **Must** | Native toolkits often have only an editable text box |
| Media: image, video, GIF (mp4), WebP/animated stickers, voice notes (OGG/Opus) play **and record**, file drag-drop, QR | **Must** | No native Rust toolkit ships a video player |
| Tray, native notifications (ideally inline reply), multi-window, global and in-app shortcuts | Should | |
| Auto-update, small installer, low idle RAM, fast cold start | **Must** (owner priority) | |
| Accessibility (screen readers) | Should | |
| Light/dark theming, Win/macOS/Linux | **Must** | |
| Open source and easy for contributors | **Must** | The contributor pool decides whether the project survives |
| WebSocket + REST + SQLite cache with offline search | **Must** | Same in every stack (Rust or Go) |

---

## 3. Candidate status (verified 2026-11-26)

| Stack | Latest stable (date) | Next | Activity / adoption | License |
|---|---|---|---|---|
| **Tauri** | 2.12.7 crate (Nov 18 2026); 2.12.0 on Sep 26 2026 | 3.0.0-alpha.6 (selectable runtime: wry **or CEF**) | 113k★, ~20M recent crate downloads | Apache-2.0/MIT |
| wry (Tauri webview layer) | 0.58.2 (Nov 26 2026) | | | Apache-2.0/MIT |
| **Wails** (Go) | **v3.0.0 on Oct 26 2026**, v3.1.0 on Nov 1 2026; v2.17.1 maintained | v3.2 nightlies | 37k★ | MIT |
| **GPUI** (Zed) | `gpui` 0.2.2 on crates.io (Oct 30 2026), published by zed-industries, pre-1.0 | | Powers Zed (96k★). Ecosystem fragmented into forks (gpui-pre, gpui-box, xgpui, rgpui, kael…) | Apache-2.0 |
| gpui-component / GPUI Kit (Longbridge) | 0.11.0 (Nov 23 2026) | | 21k★, used by Longbridge Pro | Apache-2.0 |
| **Slint** | 1.19.1 (Nov 24 2026) | | 24.7k★, 1.x stable API | GPLv3 **or** royalty-free (attribution required) **or** commercial |
| **iced** | 0.14.0 (Dec 7 2025) | 1.0 promised after 0.14 | 32k★, COSMIC desktop | MIT |
| **egui/eframe** | 0.37.0 (Oct 15 2026) | | 32.5k★ | MIT/Apache |
| **Dioxus** | 0.7.10 | 0.8.0-alpha.3 | 40k★. Desktop = wry webview; **Native (Blitz) still labelled "experimental"** | MIT/Apache |
| Freya | 0.5.4 | 0.6.0-alpha.2 | 3.5k★ (Skia) | MIT |
| Makepad | 1.0.0 (May 2025) | | 7.6k★ | MIT |
| Xilem | 0.4.0 (Oct 2025) | | 5.6k★, alpha | Apache-2.0 |
| Floem (Lapce) | 0.2.0 (Nov 2024) | | 4.3k★, slow cadence | MIT |
| **Fyne** (Go) | v2.8.3 (Nov 20 2026) | | 29k★ | BSD-3 |
| **Gio** (Go) | v0.10.3 (Sep 28 2026) | | 2.3k★ | MIT/Unlicense |
| Qt 6 via CXX-Qt / Qt Bridges for Rust | Qt Bridge for Rust 0.3 **beta** (Sep 23 2026) | | KDAB + Qt Co. | LGPL/commercial (Qt); MIT/Apache (bridge) |
| **Electron** (baseline) | 45.5.0 | | 124k★ | MIT |
| Frontend: Svelte | 5.59.2 (stable since Oct 2024) | | 90k★ | MIT |
| Frontend: SolidJS | **2.0 stable on Nov 16 2026** (10 days old) | | 37k★ | MIT |

Sources: crates.io API, npm registry, proxy.golang.org, GitHub API (queried 2026-11-26); [Tauri 2.12.6 notes](https://v2.tauri.app/release/tauri/v2.12.6/); [Tauri 3.0.0-alpha.0 notes](https://newreleases.io/project/github/tauri-apps/tauri/release/tauri-v3.0.0-alpha.0); [Wails releases](https://github.com/wailsapp/wails/releases); [Slint 1.17 blog](https://slint.dev/blog/slint-1.17-released); [iced 0.14 release](https://github.com/iced-rs/iced/releases/tag/0.14.0); [Solid 2.0 stable](https://alternativeto.net/news/2026/11/solid-2-0-reaches-stable-after-five-years-rebuilding-async-into-its-reactive-core/); [Qt Bridge for Rust 0.3](https://www.qt.io/blog/qt-bridge-for-rust-0.3-cxx-qt-compatibility-and-soundness?hsLang=en); [Dioxus Native](https://docs.rs/crate/dioxus-native/0.7.7).

---

## 4. Benchmarks (honest numbers, with caveats)

### 4.1 Idle memory, UI-only "hello window", same app across toolkits ([HeyVasily/rust-desktop-comparison](https://github.com/HeyVasily/rust-desktop-comparison), 2026-11-09, median of 5 runs on separate CI VMs, **software rendering**, 960×640)

| Toolkit | Linux PSS (MiB) | Windows private WS (MiB) | macOS footprint (MiB) | Executable (Linux / Win / mac) |
|---|---|---|---|---|
| **Slint 1.18.1** | 17.5 | **9.0** | 17.1 | 19.6 / 12.8 / 11.7 MiB |
| Qt Widgets 6.8 | 23.0 | 15.0 | 24.2 | tiny + Qt runtime (**49 MiB deployed on Windows**) |
| egui/eframe 0.37 | 96.4 | 26.9 | 28.2 | 12.0 / 12.8 / 5.4 MiB |
| GTK4 (gtk4-rs) | 211.7 | 33.2 | 43.7 | tiny + GTK runtime |
| **Tauri 2.12.5** | **338.2** | **116.2** | **40.8** | **6.6 / 8.2 / 6.3 MiB** + system webview |

Takeaways: on **macOS Tauri is close to native** (40.8 vs 17–28 MiB). On **Windows** WebView2 adds about 100 MiB. On **Linux** (WebKitGTK, software-rendered VM) it is worst at ~338 MiB PSS. GPU-accelerated desktops usually come in lower, but that is **not measured here**.

### 4.2 Windows workload (two windows, 400 shared-state updates) ([kkRelation/rust-ui-benchmark-windows](https://github.com/kkRelation/rust-ui-benchmark-windows), measured 2026-10-29/31, Windows 11, process-tree private working set, medians of 3 rounds)

| Toolkit | Hidden PWS (MB) | Workload PWS (MB) |
|---|---|---|
| **gpui-kit 0.8.1** (gpui-pre 0.3.10) | **19.0** | **24.8** |
| gpui-fast 0.1.12 | 20.4 | 25.9 |
| Makepad 1.0 | 124.9 | 133.9 |
| iced 0.14 | 133.3 | 152.0 |
| egui 0.37 | 184.9 | 189.0 |
| Dioxus Native/Blitz | 189.5 | 189.9 |
| Tauri 2.12.5 / Slint 1.16.1 | (measured, no PWS published) | |

### 4.3 Heavier real-ish UI, peak memory, macOS M1 16 GB ([mizugeek on Zenn](https://zenn.dev/mizugeeks/articles/1019cf2353d343?locale=en), 2026-08-15, peak RSS incl. helper processes, 5 modules × 500 runs, AI-assisted code, versions not stated)

| Toolkit | Gallery | Editor | Grid | 4-way split |
|---|---|---|---|---|
| Slint | 124 | 106 | 109 | 133 |
| egui | 157 | 149 | 150 | 155 |
| iced | 167 | 146 | 144 | 155 |
| Wails | 323 | 346 | 492 | 684 |
| **Tauri** | **336** | **309** | **349** | **739** |
| Fyne | 395 | 390 | 437 | 927 |
| Electron | 543 | 450 | 588 | 512 |

Takeaway: under heavy, image-rich load the webview stacks (Tauri and Wails) cost **2–5× native peak memory**. With multiple webviews they can come close to Electron's peak. **So we limit webviews to one main window by default and keep DOM size bounded through virtualization.**

### 4.4 Startup and real apps

| Measurement | Number | Source |
|---|---|---|
| Tauri vs Electron, same screen-recorder app, macOS, median of 10 launches to first window | **Tauri 311 ms / 109 MB idle / 57 MB bundle**; Electron 273 ms / 128 MB / 323 MB | [Better Stack, Jul 2026](https://betterstack.com/community/guides/scaling-nodejs/tauri-vs-electron-vs-deno-vs-electrobun/) (Tauri bundle includes FFmpeg) |
| Tauri app, macOS: native setup ~225 ms, fully painted React UI ~1 s; idle 81 MB main / ~159 MB over 4 processes; **DMG 2.9 MB** | | [tinyforge, 2026](https://dev.to/tinyforge/tauri-cold-launch-was-1s-heres-how-i-got-it-to-feel-instant-32lh) |
| Same, after "hide instead of close" pre-warming: show + focus ≈ 15–18 µs | | same |
| Linux X11 (2023): startup to final render Tauri ≈380 ms, iced ≈230 ms, egui ≈280 ms; binary 5 / 17 / 18 MB | | [Lukas Kalbertodt, 2023](http://lukaskalbertodt.github.io/2023/02/03/tauri-iced-egui-performance-comparison.html) (old, but the only side-by-side startup test found) |
| egui 0.36 vs iced 0.14, same music player, Win 11: idle 72 MB vs 143 MB; binary 11.0 vs 15.9 MB | | [Michael Blaess, Oct 2026](https://www.michaelblaess.de/en/blog/egui-vs-iced/) |
| egui (GPU) to Slint (software renderer): ~135 MB to ~30 MB RSS on Linux | | [Trystan Sarrade, Jun 2026](https://trystan-sarrade.com/article/rust-gui-135mb-to-30mb-egui-to-slint/) |
| Older counterpoint: on Windows, Tauri (WebView2) used roughly the same memory as Electron when loading heavy web apps (postman.com: 399 vs 318 MB) | | [tauri#5889](https://github.com/tauri-apps/tauri/issues/5889) (2022–24) |

### 4.5 The bar we must beat: WhatsApp's own Windows client

Meta replaced its native WinUI/UWP client with a **WebView2 wrapper of web.whatsapp.com** in 2025. Windows Latest measured **~1.2 GB while scrolling vs 316 MB for the old UWP app** (Nov 2025), and **2,157.8 MB** on one PC (Nov 2026) ([WL Nov 2025](https://www.windowslatest.com/2025/11/22/i-tested-the-new-whatsapp-for-windows-11-a-web-wrapper-and-its-a-performance-nightmare), [WL Nov 2026](https://www.windowslatest.com/2026/11/02/i-uninstalled-windows-11s-worst-app-the-2gb-ram-eating-whatsapp-and-the-website-does-the-job-with-less-while-mac-users-still-get-a-native-app/)). Beebom saw ~110 MB to ~420 MB. Lesson: **the webview isn't the problem; loading a whole web app and its data into it is.** We keep data in Rust/SQLite and only a page of it in the DOM.

---

## 5. Can each stack do the chat-critical things? (Nov 2026)

Legend: ✅ built in and mature · 🟡 partial, or needs our own work · ❌ missing or a big build · ❓ unverified

| Capability | Tauri 2 / Wails 3 (system webview) | GPUI + gpui-component | Slint 1.19 | iced 0.14 | egui 0.37 | Fyne 2.8 / Gio 0.10 | Qt 6 (CXX-Qt) |
|---|---|---|---|---|---|---|---|
| RTL / bidi text | ✅ `dir=auto`, `unicode-bidi: plaintext` | 🟡 **zed#31102 open**; RTL wrap PRs #67098/#67197 and Windows fix #67281 open (Nov 2026) | 🟡 text shaping OK, **layout mirroring open (#2294 since 2023)**; RTL elide fixed Oct 2026 | 🟡 #250 / #1877 open; bidi fix PR #3294 open | 🟡 full RTL PRs #8815/#8818/#8836 **open** (Nov 2026) | ❌ Fyne #90 open since 2019 / 🟡 Gio bidi OK | ✅ |
| Color emoji + picker | ✅ OS fonts + `emoji-picker-element` | 🟡 color glyphs OK, picker DIY | ❓ / picker DIY | 🟡 / DIY | 🟡 / DIY | 🟡 / DIY | ✅ / DIY |
| IME | ✅ | ✅ (Zed) | ✅ | ✅ (added in 0.14) | 🟡 | 🟡 | ✅ |
| Selectable rich text, links | ✅ | 🟡 (gpui-component has markdown) | ❌ `Text` not selectable (only `TextEdit.copy()`) | 🟡 `iced_selection` 3rd-party | 🟡 | 🟡 | ✅ |
| Virtual list, variable height, reverse scroll | ✅ `virtua` (reverse and bidirectional infinite scroll) | ✅ virtual list | ✅ `ListView` | 🟡 manual | ✅ immediate mode | 🟡 | ✅ |
| Video / GIF-as-mp4 | ✅ `<video>` (Linux needs GStreamer codecs) | ❌ DIY (FFmpeg + texture) | 🟡 FFmpeg / GStreamer *examples* only | ❌ 3rd-party | ❌ | ❌ | ✅ QtMultimedia |
| WebP / animated stickers | ✅ | 🟡 | 🟡 | 🟡 | 🟡 | 🟡 | ✅ |
| Voice note playback (OGG/Opus) | 🟡 WebView2 ✅; WKWebView needs macOS 15.4+ ([Safari 18.4 added Ogg/Opus](https://www.testmuai.com/web-technologies/mediarecorder/), with [reported bugs](https://frequal.com/java/OggOpusStillNotWorkingInSafari18_4.html)); WebKitGTK via GStreamer. **Fallback: Rust decode** | ❌ Rust (`opus` + `cpal`) | ❌ Rust | ❌ Rust | ❌ Rust | ❌ | ✅ |
| Voice recording | ✅ **in Rust** (`cpal` + `opus` + `ogg`), same in every stack | same | same | same | same | Go equivalent | ✅ |
| File drag-drop from OS | ✅ (paths delivered to Rust) | ✅ | 🟡 **in-app only; external DnD "still in development upstream in winit"** (1.17 notes) | ✅ | ✅ | ✅ | ✅ |
| Accessibility | ✅ ARIA → UIA / NSAccessibility / ATK | 🟡 AccessKit via gpui-component / forks | ✅ AccessKit | 🟡 upstream PR #3111 draft; #3281 closed unmerged | ✅ AccessKit | 🟡 | ✅ |
| Tray / notifications / multi-window | ✅ / 🟡 actions on desktop since plugin 2.6, **inline reply only on macOS via `user-notify`** / ✅ | 🟡 DIY tray (Zed has none) | ✅ tray since 1.17 | 🟡 | 🟡 | ✅ | ✅ |
| Theming | ✅ CSS variables | ✅ | ✅ | ✅ | 🟡 | ✅ | ✅ |
| Contributor pool | **largest** (web devs + Rust devs work separately) | small, Rust-only, churn | medium, own DSL | medium | large but immediate-mode | Go | small (C++ + Qt + Rust) |

Sources: GitHub issues zed#31102, slint#2294, iced#250 / #1877 / #3294 / #3111 / #3281, egui#8836, fyne#90 (queried via the GitHub API 2026-11-26); [Slint 1.17 notes](https://slint.dev/blog/slint-1.17-released); [Slint FFmpeg example](https://cdn.jsdelivr.net/gh/slint-ui/slint@1.16.0/examples/ffmpeg/README.md); [gpui-component](https://github.com/longbridge/gpui-component); [Tauri notification 2.6.0](https://v2.tauri.app/release/notification/v2.6.0/); [user-notify](https://docs.rs/crate/user-notify/0.4.2); [virtua](https://github.com/inokawa/virtua).

---

## 6. Option-by-option

### Tauri 2 + Svelte 5 (recommended), score 8.5/10
- **Strengths.** The complete text and media stack comes free. Rust owns everything heavy. Small installer (6–8 MiB binary, ~3 MB DMG for hello world). Mature plugins for updater, notification, tray, global-shortcut, single-instance, deep-link, window-state, clipboard, autostart. ACL/capabilities security model. The biggest contributor pool. A chat-app precedent exists: **Delta Chat** ported its desktop client to Tauri under an [NLnet grant](https://nlnet.nl/project/DeltaTauri/) and wrote the `user-notify` crate along the way.
- **Weaknesses.** Three different engines to test (WebView2 / WKWebView / WebKitGTK). **Linux WebKitGTK** is the weak spot: [NVIDIA DMABUF issues](https://v2.tauri.app/develop/debug/linux-graphics/), scroll-smoothness bugs, codecs depend on GStreamer. Windows idle is ~100 MiB above native. Each extra window is another webview.
- **Escape hatch.** Tauri 3 (alpha) adds a **CEF runtime**, so we could bundle Chromium on Linux only if WebKitGTK becomes intolerable.

### Wails v3.1 (Go) + Svelte 5 (runner-up), score 7.5/10
Same UI capabilities and costs as Tauri (system webview; on Linux it defaults to **GTK4 + WebKitGTK 6.0**). v3 ships built in: tray, notifications with actions, multi-window, a signed updater with rollback, NSIS/MSIX/DMG/AppImage/deb/rpm, and binding generation from Go source ([v3.0.0 notes](https://newreleases.io/project/github/wailsapp/wails/release/v3.0.0)). Go is easier for many contributors than Rust. Downsides: **v3 became stable only on 2026-10-26** after ~4 years of alpha/beta, a smaller plugin ecosystem than Tauri, and the owner prefers Rust. Pick this if the core team is Go-first.

### GPUI + gpui-component, score 6/10 (best raw performance, wrong time)
Lowest measured RAM (19–25 MB PWS on Windows), GPU rendering at 120 fps, IME, virtual lists, markdown, dock layouts, AccessKit (via GPUI Kit). But: **RTL isn't done** (fatal for ar/fa/ckb/he users today), there's **no video or audio**, no tray, pre-1.0 API churn, and the ecosystem is **split across many forks** (gpui-pre, gpui-box, xgpui, rgpui, kael) whose types don't interoperate. Re-evaluate when zed#31102 closes.

### Slint 1.19, score 5.5/10
Lowest idle RAM (9–17 MiB), stable 1.x API, AccessKit, tray (1.17), declarative DSL with live preview. Blockers for *this* app: no RTL layout mirroring (#2294), no selectable `Text`, external drag-drop not available yet, video only through FFmpeg/GStreamer examples, emoji picker DIY. License: GPLv3 is fine for an OSS app. The royalty-free option requires showing Slint attribution ([LICENSE](https://raw.githubusercontent.com/slint-ui/slint/HEAD/LICENSE.md)).

### Qt 6 via CXX-Qt / Qt Bridges for Rust, score 6/10
Most capable native option (RTL, IME, a11y, QtMultimedia, emoji). Telegram Desktop shows Qt can host a top-tier chat client. Costs: C++/Qt SDK toolchain for every contributor, the Rust bridge is still **beta (0.3)**, ~49 MiB Qt runtime on Windows, and LGPL compliance work. Contributor-hostile for a new OSS project.

### Dioxus 0.7 Desktop, score 6.5/10 / Tauri + Leptos (WASM), score 6/10
All-Rust UI on the same webview (Dioxus Desktop uses wry). Same memory profile as Tauri, but we lose the npm ecosystem (virtualized chat lists, emoji picker, headless a11y components) and take 0.x churn (Dioxus 0.8 alpha). Leptos adds WASM↔DOM overhead and slower iteration. Only worth it if "no JavaScript at all" is a hard rule.

### iced 0.14 (4.5), egui 0.37 (3.5), Freya / Makepad / Xilem / Floem / Dioxus Native (2.5–3.5), Fyne (2.5), Gio (3.5)
Each misses at least two must-haves: RTL (iced, egui, Fyne), accessibility (iced upstream), media (all), selectable rich text (most). Some are also experimental or alpha (Blitz, Xilem), small and niche (Makepad, Freya), or slow-moving (Floem). egui's immediate mode is a poor fit for a polished chat aesthetic.

### Electron 45 (baseline), score 4/10
Capability-complete and one engine everywhere, but 100+ MB installers and 128–590 MB memory in the benchmarks above. This is what we're beating.

---

## 7. "But I want it *very* fast". How the recommended stack gets there

Speed in a chat client comes from **architecture** more than from the widget toolkit:

1. **Instant start from cache.** Rust opens SQLite (WAL) and loads the inbox snapshot *before* the window is shown. The UI paints cached chats on first frame, then the network catches up. No spinner on launch.
2. **Rust is the engine, the webview is a dumb renderer.** No `fetch()` to WAHA from JS. JSON parsing, dedup, sorting, search, media decode and thumbnailing all run in Rust on Tokio threads.
3. **Bounded DOM.** Virtualized lists (`virtua`) keep about 30–60 message nodes mounted no matter if a chat has 50 or 50,000 messages. Pages of 50 come from SQLite.
4. **Zero-copy media.** A custom URI scheme (`waha-media://`) streams bytes from disk cache, with HTTP Range support for video seeking. No base64 over IPC, and the API key never reaches the webview.
5. **Event coalescing.** WebSocket bursts (e.g. 500 messages after reconnect) are written in one SQLite transaction and pushed to the UI as one diff per animation frame through a Tauri `Channel`.
6. **Tray mode with two settings.** *Keep warm* hides the window (re-show in ~15 µs per tinyforge). *Minimal memory* destroys the webview, leaving only the Rust core (WS + notifications) resident; re-open costs a cold webview, about 0.3–1 s. On Windows we also lower WebView2's `MemoryUsageTargetLevel` when hidden ([Microsoft WebView2 perf guidance](https://learn.microsoft.com/microsoft-edge/webview2/concepts/performance)).
7. **Small JS.** Svelte 5 compiles away most of the framework. Target is under 150 KB gzipped JS for the first screen, with secondary screens (admin, observability, webhooks) code-split.

**Performance budgets (CI-enforced in a later phase):**

| Metric | Budget |
|---|---|
| Cold start to cached inbox painted | ≤ 500 ms macOS/Windows (modern HW), ≤ 1 s Linux |
| WS event to bubble visible | ≤ 50 ms p95 |
| Scroll a 10k-message chat | 60 fps (120 on ProMotion), no long tasks > 50 ms |
| Idle RAM, window open, 1 server / 3 sessions | ≤ 120 MB macOS, ≤ 200 MB Windows, ≤ 300 MB Linux |
| Idle RAM, tray "minimal" mode | ≤ 40 MB |
| Installer | ≤ 15 MB (Win NSIS, macOS DMG); bundled emoji font optional |

---

## 8. Recommended architecture

### 8.1 Processes

```
┌──────────────────────────── waha-desktop (one OS process: Rust) ───────────────────────────┐
│                                                                                              │
│  Tauri shell (src-tauri)          waha-core (UI-agnostic library, Tokio runtime)            │
│  ├─ windows/tray/menus            ├─ ServerManager  ── per WAHA server ──┐                   │
│  ├─ commands (thin)  ◄──────────► ├─ SyncEngine (WS events + REST backfill + outbox)        │
│  ├─ Channels (UI diffs) ◄──────── ├─ Store (SQLite/WAL/FTS5)            │                   │
│  ├─ waha-media:// protocol ◄───── ├─ MediaCache (disk LRU, thumbs, Range)                    │
│  ├─ notifications / updater       ├─ Voice (cpal → opus → ogg; waveform)                     │
│  └─ keychain (API keys)           └─ Capability registry (per engine: WEBJS/NOWEB/GOWS)      │
│                                                     │ reqwest (REST, X-Api-Key)              │
│                                                     │ tokio-tungstenite (/ws?session=*&...)  │
└──────────────┬──────────────────────────────────────┼────────────────────────────────────────┘
               │ IPC (commands + Channels)             ▼
┌──────────────▼───────────────┐            WAHA server(s), self-hosted
│ System webview (UI process)  │            REST /api/...   WS /ws   files /api/files/...
│ Svelte 5 + TS (+ helpers)    │
│ WebView2 / WKWebView / WebKitGTK │
└──────────────────────────────┘
```

### 8.2 Repository / crate layout (Cargo workspace + pnpm workspace)

```
waha-desktop/
├─ crates/
│  ├─ waha-api/      typed REST client (reqwest + serde). Hand-curated, cross-checked against WAHA's Swagger/OpenAPI; progenitor as optional codegen
│  ├─ waha-ws/       WS client: one socket per server, ?session=*&events=… (+engine.event opt-in), backoff+jitter, typed Event enum
│  ├─ waha-store/    rusqlite (bundled, WAL) + rusqlite_migration; repositories; FTS5 search; Arabic-script normalisation
│  ├─ waha-media/    disk cache (content-addressed, LRU), fast_image_resize thumbs, opus/ogg voice encode+decode, waveform peaks, QR→SVG
│  ├─ waha-core/     SyncEngine, Outbox (optimistic send + retry), unread/mentions, notification policy; pure Rust, no Tauri deps
│  └─ waha-types/    shared DTOs; #[derive(TS)] (ts-rs) → generates ui/src/lib/bindings/*.ts
├─ src-tauri/        Tauri app: commands, channels, custom protocol, tray, notifications, updater, windows, keyring
├─ ui/               Svelte 5 + TS + Vite 8: routes, components, stores, i18n, themes
│  └─ mocks/         mock IPC layer → `pnpm dev:mock` runs the whole UI in a normal browser (no Rust needed)
└─ docs/
```

**Rule:** `waha-core` never imports `tauri`. That keeps it unit-testable, lets us build a CLI/TUI or a future **native GPUI/Slint shell** on the same core, and lets Rust contributors work without touching the UI (and web contributors the reverse).

### 8.3 Data flow

- **Startup:** read config → read API keys from the OS keychain (`keyring`) → open SQLite → send the inbox snapshot to the UI → show the window → connect one WS per server → **gap-fill** through REST (`/api/sessions`, chats overview, then messages after the last-seen timestamp per open/recent chat).
- **Incoming event:** `waha-ws` → `SyncEngine.normalize()` (engine-specific payload quirks) → batched `Store` transaction → `UiDiff` (upsert chat row, append message, ack change, presence…) → coalesced per 16 ms → Tauri `Channel<UiDiff>` → Svelte stores.
- **Reading history:** UI calls `messages_page(chat, before_cursor, 50)` → served from SQLite. On a cache miss, Rust fetches from WAHA, stores, then returns. The UI never talks to WAHA directly.
- **Sending:** UI calls `send_text/send_media/send_voice` → Outbox row with a temp id (optimistic bubble) → REST → reconciled on `message.any` / `message.ack`. Retried with backoff while offline.
- **Media:** `<img src="waha-media://srv/sess/fileId?thumb=320">` → Rust protocol handler → disk cache hit, or fetch `media.url` with `X-Api-Key` (header, never in the URL, per [WAHA guidance](https://waha.devlike.pro/docs/how-to/receive-messages/)) → stream with Range support.
- **Search:** FTS5 over message text with `unicode61 remove_diacritics 2`. Before indexing, normalise Arabic-script variants (ي/ی, ك/ک, alef forms, ZWNJ) so Kurdish/Persian/Arabic queries match. Optional trigram index for substring search.

### 8.4 UI layer

- **Svelte 5 (runes) + TypeScript + Vite 8.** Chosen over Solid 2.0 because Solid 2 only went stable on 2026-11-16 and its library ecosystem is still migrating, while Svelte 5 has been stable for 2 years and has a ~2.4× larger community. Solid 2 is an acceptable swap: virtua already supports it.
- **Lists:** `virtua` (reverse and bidirectional infinite scroll, dynamic heights, ~3 kB). `@tanstack/svelte-virtual` as fallback.
- **Headless a11y components:** `bits-ui` 2.x (Svelte 5).
- **Emoji:** system color emoji fonts (Apple Color Emoji / Segoe UI Emoji / Noto Color Emoji as a Linux package dependency). Picker: `emoji-picker-element` (framework-agnostic web component, IndexedDB-backed). Optional "consistent emoji" setting using `@twemoji/api` 17 assets loaded lazily.
- **Rich text:** WhatsApp-markdown parser to a safe AST (no `innerHTML`), `linkifyjs`, mention chips resolved from the contact store.
- **RTL/i18n:** CSS logical properties everywhere (`margin-inline-start`, `inset-inline-end`). `<html dir>` follows the UI locale. Each message bubble gets `dir="auto"` + `unicode-bidi: plaintext`. i18n through Paraglide JS or i18next. Ship English, Arabic, Kurdish (Sorani), Persian and Hebrew early to catch layout bugs.
- **Theming:** CSS custom-property tokens with light/dark following `prefers-color-scheme` plus a manual override. Tauri window theme keeps the native titlebar in sync. Per-session accent colors in the unified inbox.
- **Shortcuts:** in-app keymap (tinykeys-style) plus `tauri-plugin-global-shortcut` for show/hide.
- **QR / pairing code:** Rust renders the QR value to SVG (`qrcode` crate) and pushes it on each `session.status = SCAN_QR_CODE` event, so there are no authenticated image fetches from the webview.

### 8.5 Media and voice specifics

| Item | Approach |
|---|---|
| Images / stickers (WebP, animated WebP) | `<img>` through `waha-media://`. Rust makes 320/640 px thumbnails (`fast_image_resize`) |
| GIF (WhatsApp sends mp4) | `<video autoplay loop muted playsinline>` |
| Video | `<video>` + Range-capable protocol. Linux packages declare GStreamer good/bad/libav plugins (Flatpak runtime provides them) |
| Voice **record** | **Rust**: `cpal` capture → `opus` encode (48 kHz mono) → `ogg` container. That is exactly what WhatsApp/WAHA want ("only OPUS in OGG" per [WAHA docs](https://waha.devlike.pro/docs/how-to/send-messages/)), so no `convert:true` is needed (that path relies on WAHA-side conversion). Same on all OSes, and no webview mic-permission differences |
| Voice **play** | `<audio>` when `canPlayType('audio/ogg; codecs=opus')`, otherwise Rust decodes to WAV served through the protocol. Waveform peaks computed in Rust |
| File drag-drop | Tauri native drop gives OS paths to Rust, which streams the upload. File bytes never pass through JS |

### 8.6 OS integration

| Feature | Implementation |
|---|---|
| Tray | Tauri built-in tray (Linux ksni backend in Tauri 3) with unread badge, quick session switcher, pause notifications |
| Notifications | `tauri-plugin-notification` 2.8 (actions on desktop since 2.6). **Inline reply:** macOS through `user-notify` (UNTextInputNotificationAction). Windows/Linux fall back to "Reply" opening a small always-on-top **quick-reply window**. Windows toast input via WinRT can come later |
| Multi-window | Main window by default. Optional detached chat windows and a quick-reply popup. Media viewer is an in-app overlay (each extra webview costs memory) |
| Single instance, deep links, autostart, window state | official Tauri plugins |
| Secrets | API keys live in the OS keychain (`keyring` 4). The webview only sees server ids |
| Security | Strict CSP, no remote content in the webview, Tauri capabilities allow-list per window, `removeUnusedCommands` |

### 8.7 Packaging, updates, CI

- **Bundles:** Windows NSIS (+ MSI) using the WebView2 *download bootstrapper* (Win10/11 already ship Evergreen WebView2). macOS universal DMG, signed and notarized. Linux AppImage, .deb, .rpm, plus **Flathub as the primary Linux channel** (the GNOME runtime gives a consistent WebKitGTK and GStreamer).
- **Size flags** ([Tauri app-size guide](https://v2.tauri.app/concept/size/)): `lto = true`, `codegen-units = 1`, `opt-level = "s"` (or 3 for hot crates), `panic = "abort"`, `strip = true`, `removeUnusedCommands`.
- **Auto-update:** `tauri-plugin-updater` 2.14 with signed artifacts and a static `latest.json` on GitHub Releases, plus stable/beta channels. Flatpak updates go through Flathub.
- **Code signing (OSS-friendly):** SignPath Foundation (free for OSS) or Azure Artifact Signing on Windows. Apple Developer ID on macOS.
- **CI:** GitHub Actions matrix with `tauri-action` (windows-latest, macos-latest universal, ubuntu-22.04/24.04). Rust tests for crates, Vitest for UI, `tauri-driver` WebDriver smoke tests on Win/Linux. Perf budgets (§7) are measured in CI on a seeded 10k-message fixture.
- **Tauri 3:** start on 2.12 stable. Tauri 3's breaking changes are mostly at runtime selection and builder level; keep shell code thin so the migration is cheap. Tauri 3's CEF runtime is a Linux fallback option.

---

## 9. Risks and mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| WebKitGTK rendering / scroll / NVIDIA DMABUF bugs on Linux | Janky Linux UX | Flatpak with a current WebKitGTK; documented `WEBKIT_DISABLE_DMABUF_RENDERER` toggle in settings; Tauri 3 CEF runtime as last resort |
| Three webview engines behave differently (CSS, codecs, IME edge cases) | Bugs that only show on one OS | CI matrix with screenshot tests per engine; avoid bleeding-edge CSS; feature-detect codecs |
| Windows WebView2 memory (~100 MiB above native, more with images) | Misses "light" promise on Windows | One webview, bounded DOM, thumbnails not originals, `MemoryUsageTargetLevel=Low` when hidden, tray "minimal" mode |
| Ogg/Opus playback gaps in WKWebView (< macOS 15.4) | Voice notes don't play | Rust decode → WAV fallback |
| Inline-reply notifications only native on macOS | Feature gap on Win/Linux | Quick-reply mini window; later WinRT toast input |
| WAHA engine differences (WEBJS / NOWEB / GOWS support different events/endpoints) | Broken features per engine | Capability registry per session drives the UI; hide unsupported actions |
| Tauri 2 → 3 migration | Churn | Thin shell; logic lives in `waha-core` |
| Owner wants a "pure native" Rust UI later | Rewrite fear | Core/UI split means only the shell gets replaced. Track zed#31102 and slint#2294 |

---

## 10. Spike to validate before the full plan (about 1 week)

1. Tauri 2.12 + Svelte 5 skeleton with `waha-core` stubs. Measure cold start, idle RAM and installer size on **Win 11, macOS 15/26, Ubuntu 24.04 (Wayland, Intel + NVIDIA)**.
2. 10k-message seeded chat with mixed Arabic/Kurdish/English plus emoji. Check 60 fps scroll, `dir=auto` correctness, and selection/copy across bidi runs.
3. Voice: record → OGG/Opus → send via WAHA Core `sendVoice` → play back on all three engines.
4. `waha-media://` protocol with Range: seek a 200 MB video.
5. WS reconnect storm: kill WAHA and replay 2,000 events. UI must stay responsive and SQLite consistent.
6. (Optional, 1 day) Same chat list in GPUI to measure the real RAM/speed gap and confirm the RTL blocker. That gives an informed answer to "why not native".

---

## 11. Key libraries (versions as of 2026-11-26)

**Rust:** tauri 2.12.7 · wry 0.58.2 · tokio 1.54.1 · reqwest 0.13.5 (rustls) · tokio-tungstenite 0.30.0 · serde / serde_json 1.0.154 · rusqlite 0.43.0 (bundled, FTS5) · rusqlite_migration 2.9.0 · tokio-rusqlite 0.10.0 · keyring 4.2.0 · cpal 0.18.2 · opus 0.4.0 · ogg 0.9.2 · symphonia 0.6.1 · image 0.25.10 · fast_image_resize 6.2.0 · qrcode 0.15.0 · ts-rs 12.0.1 · ulid 3.0.0 · backon 1.6.0 · tracing 0.1.44 · user-notify 0.4.2 · tauri-plugin-{updater 2.14.1, notification 2.8.1, global-shortcut 2.4.1, single-instance 2.5.5, deep-link 2.6.3, window-state 2.5.0, clipboard-manager 2.5.0, autostart 2.7.0, dialog 2.8.4, opener 2.7.3, log 2.10.2}

**UI:** svelte 5.59.2 · vite 8.4.0 · @sveltejs/vite-plugin-svelte 7.3.2 · @tauri-apps/api 2.12.5 · virtua 0.56.0 · bits-ui 2.22.0 · emoji-picker-element 1.29.1 · linkifyjs 4.4.0 · @twemoji/api 17.0.3 (optional) · wavesurfer.js 8.1.1 (optional; or custom canvas waveform)

---

## 12. Sources

- Tauri: [2.12.6 release](https://v2.tauri.app/release/tauri/v2.12.6/) · [3.0.0-alpha.0 notes](https://newreleases.io/project/github/tauri-apps/tauri/release/tauri-v3.0.0-alpha.0) · [notification 2.6.0](https://v2.tauri.app/release/notification/v2.6.0/) · [Linux graphics issues](https://v2.tauri.app/develop/debug/linux-graphics/) · [App size](https://v2.tauri.app/concept/size/) · [tauri#5889 memory discussion](https://github.com/tauri-apps/tauri/issues/5889)
- Benchmarks: [HeyVasily/rust-desktop-comparison](https://github.com/HeyVasily/rust-desktop-comparison) · [kkRelation/rust-ui-benchmark-windows](https://github.com/kkRelation/rust-ui-benchmark-windows) · [mizugeek 15-framework memory benchmark](https://zenn.dev/mizugeeks/articles/1019cf2353d343?locale=en) · [Better Stack Tauri/Electron/Deno/Electrobun](https://betterstack.com/community/guides/scaling-nodejs/tauri-vs-electron-vs-deno-vs-electrobun/) · [tinyforge Tauri cold launch](https://dev.to/tinyforge/tauri-cold-launch-was-1s-heres-how-i-got-it-to-feel-instant-32lh) · [Lukas Kalbertodt 2023](http://lukaskalbertodt.github.io/2023/02/03/tauri-iced-egui-performance-comparison.html) · [Michael Blaess egui vs iced](https://www.michaelblaess.de/en/blog/egui-vs-iced/) · [Trystan Sarrade egui→Slint](https://trystan-sarrade.com/article/rust-gui-135mb-to-30mb-egui-to-slint/)
- WhatsApp WebView2: [Windows Latest Nov 2025](https://www.windowslatest.com/2025/11/22/i-tested-the-new-whatsapp-for-windows-11-a-web-wrapper-and-its-a-performance-nightmare) · [Windows Latest Nov 2026](https://www.windowslatest.com/2026/11/02/i-uninstalled-windows-11s-worst-app-the-2gb-ram-eating-whatsapp-and-the-website-does-the-job-with-less-while-mac-users-still-get-a-native-app/) · [Notebookcheck](https://www.notebookcheck.net/WhatsApp-ditches-native-Windows-11-app-in-favor-of-Microsoft-WebView2.1063682.0.html)
- Frameworks: [Slint 1.17](https://slint.dev/blog/slint-1.17-released) · [Slint license](https://raw.githubusercontent.com/slint-ui/slint/HEAD/LICENSE.md) · [slint#2294](https://github.com/slint-ui/slint/issues/2294) · [zed#31102](https://github.com/zed-industries/zed/issues/31102) · [gpui-component](https://github.com/longbridge/gpui-component) · [iced 0.14](https://github.com/iced-rs/iced/releases/tag/0.14.0) · [iced#250](https://github.com/iced-rs/iced/issues/250) · [iced#3111](https://github.com/iced-rs/iced/pull/3111) · [egui#8836](https://github.com/emilk/egui/pull/8836) · [fyne#90](https://github.com/fyne-io/fyne/issues/90) · [Wails releases](https://github.com/wailsapp/wails/releases) · [Wails v3.0.0](https://newreleases.io/project/github/wailsapp/wails/release/v3.0.0) · [Dioxus Native](https://docs.rs/crate/dioxus-native/0.7.7) · [Qt Bridge for Rust 0.3](https://www.qt.io/blog/qt-bridge-for-rust-0.3-cxx-qt-compatibility-and-soundness?hsLang=en) · [Solid 2.0](https://alternativeto.net/news/2026/11/solid-2-0-reaches-stable-after-five-years-rebuilding-async-into-its-reactive-core/) · [virtua](https://github.com/inokawa/virtua)
- Platform: [user-notify](https://docs.rs/crate/user-notify/0.4.2) · [Delta Chat Tauri (NLnet)](https://nlnet.nl/project/DeltaTauri/) · [Safari MediaRecorder / Ogg Opus](https://www.testmuai.com/web-technologies/mediarecorder/) · [Ogg Opus Safari 18.4 report](https://frequal.com/java/OggOpusStillNotWorkingInSafari18_4.html) · [WebView2 performance](https://learn.microsoft.com/microsoft-edge/webview2/concepts/performance)
- WAHA: [Events / WebSocket](https://waha.devlike.pro/docs/how-to/events/) · [Receive messages (media URLs and auth)](https://waha.devlike.pro/docs/how-to/receive-messages/) · [Send messages (voice OGG/Opus, convert)](https://waha.devlike.pro/docs/how-to/send-messages/)
- Package versions: crates.io API, registry.npmjs.org, proxy.golang.org, GitHub REST API, all queried 2026-11-26.
