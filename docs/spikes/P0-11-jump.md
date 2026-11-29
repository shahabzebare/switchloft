# P0-11: Jump-to spike

Spec: [#12](https://github.com/shahabzebare/switchloft/issues/12). Plan: §5.4 (thread rendering, jump-to), §4.10 (`messages_around`), §5.1 (no positioned-list packages).

The question: can the thread jump to any message or date in the 10,000-message chat, and page in both directions from there, with only `CustomScrollView`'s `center` key, no visible jumps, and no extra package?

## Results

- **Yes, with no extra package.** `pubspec.yaml` and `pubspec.lock` have neither `scrollable_positioned_list` nor `super_sliver_list`, and a test checks that.
- **The target lands in place on the first frame.** After a jump, the target's top edge is 30 % of the way down the view, and its row flashes and fades over 1.5 s. Nothing is measured: see "How the target is placed".
- **Pages arrive without moving anything.** Older pages load near the top and newer pages near the bottom, 50 at a time, and the target doesn't move by a pixel when they arrive (AC2's widget test).
- **Going back to live needs no switch at all.** The jump layout is the live layout from P0-10 with a different first message below the centre, so once the newest message is loaded the thread simply is live (AC3's widget test).
- **Four ways to jump:** a random message, the quoted message (tap a quote), a date (the first message on or after local midnight), and back to the latest. A date after the last message leaves the view alone and says so.
- **A jump costs one busy frame.** The first frame of the new layout builds every row in view from scratch, in 10 to 12 ms at the median on an M4. At 60 Hz, one of 45 jumps dropped a frame, and paging after a jump dropped none. See "Frame timings".
- **Rust finds jump targets in microseconds.** In a release build, a jump window of 101 messages takes about 10 µs and a date lookup about 4 µs (the ignored test `real_tenk_fixture_loads_with_every_media_file`). All 998 quotes in the 10k chat resolve to their message.

## Recordings

Each kind of jump, on macOS, from `just spike-jump`. The app records itself: the integration test captures the app's own frames, and the driver makes them into GIFs that play in real time. They're 960×576, three quarters of the 1280×768 window. The messages are the generated 10k chat.

**Random message.** The toolbar's shuffle button. The thread is laid out afresh around a random message, 30 % down the view, and its row flashes and fades.

![Jump to a random message](https://github.com/shahabzebare/switchloft/blob/d47f46878d1c5da4413f2cbe87b0b71432cb9ddb/p0-11/p0-11-random.gif?raw=true)

**Quoted message.** Tap the quote in a reply ("Running a bit late"). The quoted message comes up in the same place, highlighted.

![Jump to a quoted message](https://github.com/shahabzebare/switchloft/blob/d47f46878d1c5da4413f2cbe87b0b71432cb9ddb/p0-11/p0-11-quote.gif?raw=true)

**Date.** The calendar button opens the date picker on the newest message's day, 31 December 2025. Pick 15 December, then OK. The first message after local midnight, at 00:09, comes up 30 % down the view.

![Jump to a date](https://github.com/shahabzebare/switchloft/blob/d47f46878d1c5da4413f2cbe87b0b71432cb9ddb/p0-11/p0-11-date.gif?raw=true)

**Back to the latest.** After a random jump, the round button at the bottom loads the newest page. The newest message sits at the bottom, and the button goes away: the thread is live.

![Back to the latest](https://github.com/shahabzebare/switchloft/blob/d47f46878d1c5da4413f2cbe87b0b71432cb9ddb/p0-11/p0-11-latest.gif?raw=true)

**No messages on or after the date (R7).** Pick 1 January 2026, after the last message. The view stays where it is, and a snack bar says "No messages on or after 2026-01-01".

![No messages on or after the date](https://github.com/shahabzebare/switchloft/blob/d47f46878d1c5da4413f2cbe87b0b71432cb9ddb/p0-11/p0-11-no-messages.gif?raw=true)

## Frame timings

<!-- jump-timings:begin -->

- Machine: Mac16,10, Apple M4
- OS: macOS 27.2.1
- Display refresh rate: 75 Hz
- Window: 1280×768 logical px at 1.0×
- Build: profile (`just spike-jump`), commit b56b9a1, 2026-11-29
- Each jump: from the call that starts it until the highlight has faded (about 1.7 s, so most frames only fade the highlight). The slowest frame of a jump is the first frame of its new layout.
- Paging: after a jump to message 5,000, up 20 viewports and down 40, moving 80 px every frame.
- From the call to the new lists (the bridge round trip and the Dart work) over the 40 random, quote and date jumps: median 0 ms, slowest 4 ms.

| Jump | Jumps | Frames | Build p50 / p90 / p99 (ms) | Raster p50 / p90 / p99 (ms) | Slowest build per jump, median / max (ms) | Slowest raster per jump, median / max (ms) | Frames over 16.7 ms | Frames over 13.3 ms |
|---|---|---|---|---|---|---|---|---|
| Random message | 20 | 4503 | 0.3 / 0.9 / 1.3 | 1.5 / 1.9 / 2.2 | 11.7 / 18.7 | 4.6 / 9.1 | 1 | 6 |
| Quoted message | 10 | 2250 | 0.3 / 0.9 / 1.0 | 1.4 / 1.8 / 2.1 | 10.3 / 13.2 | 4.7 / 14.0 | 0 | 1 |
| Date | 10 | 2255 | 0.3 / 0.9 / 1.0 | 1.5 / 1.8 / 2.0 | 10.1 / 11.3 | 4.9 / 5.2 | 0 | 0 |
| Back to the latest | 5 | 1120 | 0.3 / 0.3 / 1.5 | 1.4 / 1.5 / 1.7 | 5.2 / 6.7 | 1.7 / 1.8 | 0 | 0 |
| Paging after a jump (one run) | 1 | 760 | 0.7 / 2.2 / 3.9 | 1.7 / 2.7 / 3.1 | 6.8 / 6.8 | 4.9 / 4.9 | 0 | 0 |

<!-- jump-timings:end -->

What the numbers say:
- **A jump costs one frame of real work.** The slowest frame of each jump is the first frame of the new layout, which builds every row in view and in the cache extent from scratch. Its build takes a median of 10 to 12 ms for random, quote and date jumps, and 18.7 ms at worst. Every later frame only fades the highlight: build p99 1.3 ms, raster p99 2.2 ms.
- **At 60 Hz, one of the 45 jumps dropped a frame:** a random jump, at 18.7 ms. At this display's 75 Hz (13.3 ms), 7 frames went over: 6 in random jumps and 1 in a quote jump (a raster of 14.0 ms). A jump replaces the whole view, so a late first frame shows the new place a frame later. There's no motion for it to break.
- **Back to the latest is cheaper:** its slowest build is 5.2 ms at the median and 6.7 ms at worst.
- **The bridge isn't the bottleneck.** From the call to the new lists takes a median of 0 ms and at most 4 ms (the stopwatch counts whole milliseconds), so the new layout is drawn on the next frame.
- **Paging after a jump drops nothing.** 760 frames at 80 px a frame (6,000 px a second at 75 Hz), through 60 viewports with pages loading at both ends: no frame over 13.3 ms, and build p99 3.9 ms.

Limits of this run:
- **One Mac:** an M4, on a 75 Hz display at 1.0×. A Retina display at 2.0× has four times the pixels to raster, and a slower Mac builds the first frame more slowly.
- **Simpler bubbles:** the spike's bubbles have text, formatting, quotes, images and a voice placeholder, but no reactions, receipts or link previews.

**For #73:** watch the first frame of a jump. If the production bubbles push it over budget, build less on that frame, for example with a smaller cache extent until the first layout is done.

## Findings

### 1. Use the live layout for jumps too

The spec suggests a non-reversed `CustomScrollView` for jumps: older messages before the centre, the target and newer messages as the centre sliver, and `anchor: 0.3`. It asks for whichever layout makes R4, going back to live, simplest.

The simplest is the live layout itself. P0-10's thread is a reversed view with two slivers around a centre key:
- **The centre:** older messages, newest first, growing up as older pages are appended.
- **Below the centre:** newer messages, oldest first, growing down as newer pages and new messages are appended.

When the screen opens, the centre holds the newest page and nothing is below it. After a jump, the target is the *first message below the centre* and the centre holds what came before it. Same widgets, same rules: no loaded message ever changes its index, in either direction.

So R4 needs no rebuild and no switch. Once the newest message is loaded, new messages go at the end of the sliver below the centre, exactly as in the live thread, and nothing on screen changes. The non-reversed layout would need a rebuild into the reversed one at the bottom, keeping the bottom message in place across two different layouts.

**For #73:** keep one layout. "Jump" means "replace both lists and lay out afresh"; "live" means "the newest message is loaded".

### 2. How the target is placed: a start offset clamped inside the first layout

With the target's top edge at the centre, offset 0 puts the target at the bottom of the view. Two ways to move it up:

1. **`anchor: 0.7`** (in a reversed view, the anchor is measured from the bottom). This leaves a blank gap under the newest message when the target is near the end: the anchor pins the centre at 30 % from the top, even when less than 70 % of a screen of messages is below it. Jumping to a recent quote, the most common jump, would show the newest message floating in the middle of the screen.
2. **A start offset of minus 0.7 of the viewport, clamped to the content.** This is what the spike does. `JumpScrollController` gives the new view a scroll position that sets its first offset inside the first layout (`applyContentDimensions`), from the extents the viewport has just reported. If less than 70 % of a screen is below the target, the offset stops at the newest message, which sits at the bottom, with the target above it.

Neither measures an item. The clamp sees only the viewport's scroll extents, which are exact here: the slivers lay out every item within 0.7 of a screen plus the cache extent (250 px) of the target. A plain `initialScrollOffset` outside the content would not work: the scroll physics would bounce it back, animated.

**For #73:** this is about 40 lines (`jump_scroll_controller.dart`). The production thread can start from it.

### 3. Pages asked for before a jump must be dropped

A page can still be on its way when the user jumps. If it landed in the new lists, it would put messages from the old place into the new one. The controller counts layouts (`generation`). A page asked for in an older layout is dropped when it arrives, and the next page is asked for afresh. When two jumps overlap, the last one wins. Both cases have tests.

### 4. Quotes jump by their bare WhatsApp ID

WAHA's `replyTo.id` is the bare ID of the quoted message, the third part of its serialized ID `{fromMe}_{chatId}_{id}[_{participant}]` (research: receiving-chats-events §4.2). The spike indexes every message by its bare ID when the chat opens, and gives each quote the pk of its message. A quote whose `id` is a full serialized ID is found too. Quotes of messages that aren't in the chat show as before, but can't be tapped.

**For #73:** the store needs an index on the bare message ID, as the research already says.

### 5. Smaller points

- **"Live" happens when the newest page lands, not when the user reaches the bottom.** In this layout the two are the same on screen. A new message that arrives while the user is above the bottom waits below the view, as in P0-10.
- **Jump-to-date uses local midnight,** computed in Dart and passed to Rust in seconds. Rust returns the earliest message at or after it (the lowest pk among equal times), which is what an `ORDER BY ts, pk` index gives.
- **The highlight** is a coloured box behind every row, transparent except on the target. That keeps each row's widgets the same when a highlight starts or ends. A transparent box still draws a rectangle, one per visible row; that cost is in the timings above.
- **The add-message button** works only when the thread is live: the next pk is unknown before the newest message is loaded.

## How to run it

- `just spike-thread`: the app in profile mode. Open **Spikes → Thread (P0-10)**. The toolbar has **Jump to a random message** and **Jump to a date**. Tap a quote to jump to its message. The round button at the bottom goes back to the latest.
- `just spike-jump`: the measurement and the recordings above. A profile build is driven by `flutter drive`. The host-side driver writes the timings into this file and the GIFs into `app/build/spike-recordings/`. It needs `ffmpeg`, and the screen awake.

Each recipe runs `just fixtures` first if the 10k chat hasn't been generated.
