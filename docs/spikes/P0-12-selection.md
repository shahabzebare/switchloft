# P0-12: Selection spike

Spec: [#13](https://github.com/shahabzebare/switchloft/issues/13). Plan: §5.4 (selection), §13 risk 2.

The question: does Flutter's `SelectionArea` work across bubbles in the lazy, reversed thread, or does the thread need per-bubble selection with a Copy action?

## Decision

**Selection per bubble (mode B) is the default (R5).** Selection across bubbles (mode A) fails R4's first criterion on the messages this app is for. When a selection passes through a right-to-left paragraph, Flutter leaves out a left-to-right run at its visual edge:
- "نحتاج إلى مراجعة الخطة، أرسلت لك الصور tomorrow" copies without "tomorrow";
- "1. لنلتقِ في المقهى" copies without the "1".

The copy then differs from what the user selected, without any sign of it. Mode B gives a copy that is always right: right-click, Copy, or a click and Cmd/Ctrl+C, copy the whole message.

The gate (#19) needs selection to be acceptable or the fallback accepted. Accepting the fallback is the owner's decision.

| R4 criterion | Mode A on macOS |
|---|---|
| The copied text matches the selected bubbles, in reading order, with one line break between bubbles | **No.** Reading order and line breaks: yes, oldest first, with the delegate in finding 2. Text: no. A right-to-left paragraph that starts or ends with a left-to-right run loses that run (finding 1). |
| A selection survives scrolling out and back, or copying still returns the full text | **Yes.** Out of view and back, Cmd+C copies the same text, and the highlight comes back. |
| No exceptions are logged | **Yes,** none in the runs. The first version of the debug toggle crashed Flutter (finding 4). That's the toggle, not selection. |
| RTL highlights cover exactly the selected characters | **For an Arabic reader to check** (the stills below). Two things are visible: the "1." left out of the copy isn't highlighted, and the highlight has gaps between Arabic words. |

## Results on macOS

<!-- selection-results:begin -->

- Machine: Mac16,10, Apple M4
- OS: macOS 27.2.1
- Display refresh rate: 75 Hz
- Window: 1280×768 logical px at 1.0×
- Build: profile (`just spike-selection`), commit 9770b4a, 2026-11-29

| Scenario (R3) | Result | Notes | Recording |
|---|---|---|---|
| Drag across 4 bubbles, then Cmd+C | Fail | line 2 lacks "tomorrow" (of "نحتاج إلى مراجعة الخطة، أرسلت لك الصور tomorrow"). | [p0-12-drag](#p0-12-drag) |
| Order of the copied text in the reversed list | Pass | One line per bubble, oldest first (pks 9997, 9998, 9999, 10000, top to bottom), one line break between bubbles. The line contents are the row above. | [p0-12-drag](#p0-12-drag) |
| Right-click, Copy | Fail | The menu shows Copy and Select All. Copy copied the same text as Cmd+C. line 2 lacks "tomorrow" (of "نحتاج إلى مراجعة الخطة، أرسلت لك الصور tomorrow"). | [p0-12-context-menu](#p0-12-context-menu) |
| Scroll the selection out of view (disposed) and back | Pass | Out of view and back in view, Cmd+C copied the same text as before scrolling. The highlight is shown again. | [p0-12-scroll-out](#p0-12-scroll-out) |
| Drag past the top edge: the list scrolls while selecting | Fail | Scrolled 515 px while held 12 px above the list for 2 s. The copy has 13 of the 13 texts from the top of the view down to where the drag started. line 3 lacks "1" (of "1. لنلتقِ في المقهى"); line 11 lacks "tomorrow" (of "نحتاج إلى مراجعة الخطة، أرسلت لك الصور tomorrow"). | [p0-12-auto-scroll](#p0-12-auto-scroll) |
| Arabic, English and mixed bubbles, LTR app | Fail | line 3 lacks "1" (of "1. لنلتقِ في المقهى"). Stills `p0-12-bidi-ltr-whole.png` and `p0-12-bidi-ltr-partial.png` show the highlight, for an Arabic reader to check (R4). | [p0-12-bidi-ltr](#p0-12-bidi-ltr) |
| Arabic, English and mixed bubbles, RTL app | Fail | line 3 lacks "1" (of "1. لنلتقِ في المقهى"). Stills `p0-12-bidi-rtl-whole.png` and `p0-12-bidi-rtl-partial.png` show the highlight, for an Arabic reader to check (R4). | [p0-12-bidi-rtl](#p0-12-bidi-rtl) |
| Frame times while a large selection exists | See the timings | Cmd+A selects only the bubbles built at that moment: 9 texts. So the large selection is an 8 s drag past the top edge: 25 texts (825 characters), then scrolling up 20 viewports and down again. | [p0-12-large-selection](#p0-12-large-selection) |
| Mode B: drag over the mixed message and past its end, then Cmd+C | Fail | line 1 lacks "1" (of "1. لنلتقِ في المقهى"). | [p0-12-mode-b](#p0-12-mode-b) |
| Mode B: right-click the mixed message, Copy | Pass | Copied the whole message. | [p0-12-mode-b](#p0-12-mode-b) |
| Mode B: click the mixed message, Cmd+C | Pass | Copied the whole message. | [p0-12-mode-b](#p0-12-mode-b) |

**Errors logged during the run:** none.

**Frame times, scrolling up 20 viewports and down again, no selection:**

| Phase | p50 (ms) | p90 (ms) | p99 (ms) |
|---|---|---|---|
| Build | 0.8 | 1.9 | 3.7 |
| Raster | 1.3 | 1.8 | 2.9 |

- Frames measured: 472
- Frames with build or raster time over 16.7 ms: 0.0 %
- Frames with build or raster time over 13.3 ms (one frame at 75 Hz): 0.0 %

**The same, with a large selection (an 8 s drag past the top edge):**

| Phase | p50 (ms) | p90 (ms) | p99 (ms) |
|---|---|---|---|
| Build | 0.8 | 1.8 | 2.9 |
| Raster | 1.3 | 1.7 | 2.5 |

- Frames measured: 465
- Frames with build or raster time over 16.7 ms: 0.0 %
- Frames with build or raster time over 13.3 ms (one frame at 75 Hz): 0.0 %

<!-- selection-results:end -->

## Recordings

The app's own frames, played back in real time at 960×576, three quarters of the window. The mouse pointer isn't drawn.

#### p0-12-drag

Mode A: a drag from the first text to the last of four bubbles, then Cmd+C. "tomorrow", at the left end of the second bubble, stays outside the highlight.

![p0-12-drag](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-drag.gif?raw=true)

#### p0-12-context-menu

Mode A: right-click inside the selection, then Copy.

![p0-12-context-menu](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-context-menu.gif?raw=true)

#### p0-12-scroll-out

Mode A: the selection scrolls three viewports out of view and back, with Cmd+C each way.

![p0-12-scroll-out](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-scroll-out.gif?raw=true)

#### p0-12-auto-scroll

Mode A: a drag that starts on the bottom text and is held above the list. The list scrolls while selecting.

![p0-12-auto-scroll](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-auto-scroll.gif?raw=true)

#### p0-12-bidi-ltr

Mode A, LTR app: a drag across an Arabic, an English and a mixed bubble.

![p0-12-bidi-ltr](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-bidi-ltr.gif?raw=true)

#### p0-12-bidi-rtl

Mode A, RTL app: the same drag.

![p0-12-bidi-rtl](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-bidi-rtl.gif?raw=true)

#### p0-12-large-selection

Mode A: scrolling with a 25-text selection, made by an 8 s drag past the top edge.

![p0-12-large-selection](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-large-selection.gif?raw=true)

#### p0-12-mode-b

Mode B: on the mixed message, a drag past its end and Cmd+C, then right-click Copy, then a click and Cmd+C.

![p0-12-mode-b](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-mode-b.gif?raw=true)

#### Stills of the Arabic highlights

Each at full size. **Whole:** the drag across the three bubbles. **Partial:** from the middle of the Arabic bubble to the middle of the English one. These are for an Arabic reader to check (R4).

| | Whole | Partial |
|---|---|---|
| LTR app | ![LTR, whole](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-bidi-ltr-whole.png?raw=true) | ![LTR, partial](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-bidi-ltr-partial.png?raw=true) |
| RTL app | ![RTL, whole](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-bidi-rtl-whole.png?raw=true) | ![RTL, partial](https://github.com/shahabzebare/switchloft/blob/c525fc65258ca6dcb68838107c1ac25e53602d4b/p0-12/p0-12-bidi-rtl-partial.png?raw=true) |

## Findings

### 1. Selections through right-to-left paragraphs drop left-to-right runs at the edges

When a selection passes through a right-to-left paragraph, a left-to-right run at either end of it falls outside the selection. It looks as if Flutter takes the paragraph's selection from its visual edges rather than from its first and last characters; that is a guess from the results, not from Flutter's code. What was dropped:
- a number at the start, as in a numbered list ("1. لنلتقِ…");
- an English word at the end ("…الصور tomorrow").

Pure Arabic and pure English paragraphs copy whole. Where the drag starts matters less than expected:
- the first bubble of a drag kept its run once: "@22222222202 هذه…", dragged from its right end, copied with the mention;
- in mode B, dragging from the right end of "1. لنلتقِ…" to below the bubble still left out the "1".

The still shows the left-out "1." without a highlight, so the highlight and the copy agree.

**For #74:**
- Keep the whole-message Copy: it copies the message as sent, so this can't affect it.
- Report it upstream with a minimal example: one `SelectionArea` and three `Text`s, the middle one right-to-left and ending in an English word.
- Mode A could come back once that's fixed. The rest of mode A works.

### 2. `SelectionArea` joins bubbles with nothing between them

Flutter joins the selected text of a `SelectionArea`'s children with nothing between them. Three bubbles copy as `Message 98Message 99Message 100`. Mode A gives each bubble a `SelectionContainer` with a small `StaticSelectionContainerDelegate` that ends the bubble's text with a line break, and Copy drops the last one (`thread_selection.dart`, about 30 lines). The copy is then one line per bubble, oldest first.

### 3. Select All selects only the bubbles that are built

Cmd+A in the lazy list selects the bubbles on screen and in the cache extent, not the chat. The run's count is in the results table. For #74, Select All in a thread should either be left out or select loaded messages through the store, not the widgets.

### 4. Don't move a lazy list out from under a `SelectionArea`

The first debug toggle kept the thread with a `GlobalKey` while it added or removed the `SelectionArea` above it. Flutter then threw in `_SelectionKeepAliveState.remove` (a null check), as the bubbles' selection containers were unmounted. The toggle now builds the thread afresh at the same scroll offset, which `JumpScrollController` already does for jumps. For #74: keep the selection mode fixed for the thread's lifetime, or rebuild the list when it changes.

### 5. Frame times with a large selection

Scrolling up 20 viewports and down again, 80 px a frame:
- **Without a selection:** build p99 3.7 ms and raster p99 2.9 ms.
- **With a 25-text selection:** build p99 2.9 ms and raster p99 2.5 ms.

No frame went over 13.3 ms (one frame at 75 Hz) in either run. A selection doesn't slow scrolling. Cmd+A can't make a large selection here (finding 3), so the run makes one by dragging past the top edge for 8 s.

### 6. Mode B as built

- **One `SelectionArea` per bubble.** The sender, quote, media and time are `SelectionContainer.disabled` in both modes (R2).
- **Copying:**
  - Cmd/Ctrl+C copies the selection, or the whole message when nothing is selected.
  - The context menu has one item, Copy, which copies the whole message.
  - A click focuses the bubble.
  - Both override `CopySelectionTextIntent`, which `SelectableRegion` registers as overridable.
- **The whole message is copied as sent,** with WhatsApp's markers such as `*bold*`. #74 decides whether to strip them.
- **Limits:** a selection can't cross bubbles, and a drag inside a mixed bubble has finding 1.

### 7. How the run works

- **Real gestures and keys, recorded in-app.** `just spike-selection` drives mode A with real mouse gestures and key presses in a profile build on the 10k chat, and records the app's own frames, as in P0-11. The recordings don't show the mouse pointer.
- **Your clipboard isn't touched.** The run intercepts Flutter's clipboard calls on the platform channel. It checks the text Flutter hands to the system, and never writes to the user's clipboard.
- **Keys in profile builds:** the run gives the physical keys. `flutter_test` finds a simulated key's physical key by its debug name, which profile builds drop, so it threw on Cmd+C.

## Needs the owner

- **Windows 10 or 11, and Ubuntu 24.04:**
  1. Run **Actions → Spike builds → Run workflow** on this branch.
  2. Open **Spikes → Thread (P0-10)** in the build, and repeat the R3 scenarios with Ctrl+C and the context menu, in both modes. The toolbar's selection button switches modes.
  3. Add the results as rows to this file.
- **An Arabic reader:** check that the highlights in the stills cover the right characters.
- **The gate (#19):** accept or reject selection per bubble.

## How to run it

- `just spike-thread`: the app in profile mode. Open **Spikes → Thread (P0-10)**. The toolbar's selection button switches between selection per bubble (the default) and across bubbles.
- `just spike-selection`: the macOS run above. The driver writes the results table into this file, the GIFs into `app/build/spike-recordings/` and the stills into `app/build/spike-screenshots/`. It needs `ffmpeg`, and the screen awake.

Each recipe runs `just fixtures` first if the 10k chat hasn't been generated.
