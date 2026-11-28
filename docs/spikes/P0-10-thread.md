# P0-10: Thread spike

Spec: [#11](https://github.com/shahabzebare/switchloft/issues/11). Plan: §5.4 (thread rendering), §1 (budgets), §11 (Phase 0 gate).

The question: can a Flutter thread scroll a 10,000-message Arabic and English chat smoothly, with formatted mixed-direction bubbles, images and voice notes, and load older pages without a visible jump?

## Results so far

- **Older pages never move the screen.** The integration test (AC1) loaded all 200 pages of 50 messages from the real 10k chat through the Rust spike API. Before each page landed it recorded where every bubble on screen was. The largest move was **0.0 px**.
- **New messages never move the screen.** When the list is at the bottom, a new message shows there. When the user is scrolled up, nothing on screen moves (AC2). This needed a change to the planned layout: see "Findings" below.
- **Opening the chat is fast.** Rust reads and indexes the 10k chat, with every image size and voice length, in 28 ms in a release build (94 ms in debug).
- **Frame timings: pending.** See the next section.

## Frame timings

<!-- frame-timings:begin -->
Pending: this needs a profile run on the dev Mac with the screen awake.

Two runs on 2026-11-28 were not valid. The screen was locked and the display was off (`CGSSessionScreenIsLocked`, `pmset -g log`), and macOS barely draws then:
- the first run drew about 10 frames a second on a 75 Hz display;
- the second didn't finish within its 20-minute limit.

Their numbers are not used. Run `just spike-thread-perf` with the screen on; it rewrites this section.
<!-- frame-timings:end -->

The run moves the list the same distance every frame (6,000 px/s divided by the display's refresh rate), from the newest message to the oldest and back. It reports the frames actually drawn per second, so a throttled run shows up in the numbers.

## Findings

### 1. One reversed `SliverList` can't take new messages while the user is scrolled up

The spec planned one `SliverList.builder` with new messages inserted at index 0.
- **What happens:** inserting at index 0 moves every loaded item to a new index. Flutter's `SliverMultiBoxAdaptorElement.performRebuild` then gives each moved item the *old layout offset of its new index*, and lays the list out again from there.
- **Measured:** in the widget test the screen jumped 48 px for a new 68 px bubble. The jump isn't the bubble's height, so laying the new bubble out first to measure it can't cancel it. I tried that, and the screen still moved.
- **What works:** two `SliverList.builder`s around a centre key, the layout plan §5.4 already gives for jump-to.
  - **The history** is the centre sliver: newest first, with older pages appended at its end, growing up.
  - **Messages added since the screen opened** are a second sliver below the centre, oldest first, with new ones appended at its end, growing down.
  - No item ever changes index, so neither older pages nor new messages move anything on screen. If the list was at the bottom, it scrolls to the new bottom after the message is laid out. That takes one frame: for that frame the new message is just below the view. #73 could scroll in the same frame.
- **For #12 and #73:** jump-to fits the same shape. The jump target becomes the centre, with older messages above and newer ones below. Production code should keep "no existing item changes index" as a rule.

### 2. Outrunning the pages bounces on macOS

R3 asks for the next page while 1.5 screens of content are still above. While the user stays below that point, pages land before the top comes into view (finding 1, and AC1's 0.0 px).

An earlier version of the AC1 test kept scrolling while it held a page back. It reached the list's *estimated* top, which was too high, because a `SliverList` estimates the height of items it hasn't laid out yet. On macOS the list then bounced back (bouncing scroll physics), by up to 38 px on 6 of 200 pages.

With Rust serving a page in about a millisecond, a user would rarely outrun it. For #73:
- show a loading row at the top;
- load from further away (for example 3 screens) on slow disks.

### 3. The macOS App Sandbox hides the repo, but not completely

The macOS app runs in the App Sandbox (`DebugProfile.entitlements`), so it can't read `--dart-define=SPIKE_FIXTURE_DIR` in the repo. Worse, it can *stat* the file there, so `File.existsSync()` says yes and only the read fails.
- `findFixtureDir` now checks that the file can be opened.
- A build phase (`tools/spikes/copy-spike-data.sh`) copies the fixtures into the app bundle in Debug and Profile builds.

In production the store and media cache live in the app's own container, so this only affects spikes and tests. Whether to keep the sandbox at all is a separate decision for the owner. The plan ships a notarized DMG, which doesn't require it.

### 4. Bubbles

- **Image boxes:** sizing image boxes from the DTO (R8) means nothing shifts when images decode. `cacheWidth` is the box width × device pixel ratio.
- **Link recognizers:** each bubble owns its recognizers and disposes them after the frame that replaces them, because the old `RichText` still points at them until then. A test counts live recognizers.
- **Phone numbers:** numbers in sender and reply labels must be laid out left to right. Otherwise, in an RTL app, "+447700900123" reads "447700900123+".
- **Reply previews** show the quoted text without formatting (a spike shortcut).

### 5. Builds on this Mac

The repo is under `~/Desktop`, which this Mac syncs to iCloud Drive. Xcode's SQLite build database (`build.db`) then fails now and then with `disk I/O error`, even with Claude Code's sandbox disabled. That happened four times during this spike. Deleting `XCBuildData` fixed it three times; building from a git worktree in `/tmp` worked both times it was tried. See `CLAUDE.md` (#170).

## How to run it

- `just spike-thread`: the app in profile mode. Open **Spikes → Thread (P0-10)**. The toolbar has **Add a message** (R5) and **Scroll and measure** (R11). The second scrolls to the oldest message and back, then shows the frame timings.
- `just spike-thread-test`: the paging integration test (AC1).
- `just spike-thread-perf`: the measurement above. A profile build is driven by `flutter drive`, and the host-side driver writes this section. Keep the screen awake while it runs.
- `just spike-thread-shots`: screenshots into `app/build/spike-screenshots/`.

Each recipe runs `just fixtures` first if the 10k chat hasn't been generated.
