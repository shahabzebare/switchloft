// Jumps in the thread spike against the real 10k chat (spec P0-11, AC6).
// Run with `just spike-jump`: a profile build driven by `flutter drive`.
//
// 1. Frame timings: random, quote, date and back-to-latest jumps, then
//    paging both ways after a jump. Nothing is captured while timing.
// 2. Recordings: each kind of jump again, recorded from inside the app
//    (the app's own frames, captured from a RepaintBoundary), so no screen
//    recording permission is needed.
//
// test_driver/spike_driver.dart writes the timings into
// docs/spikes/P0-11-jump.md and turns the recordings into GIFs in
// app/build/spike-recordings/.
import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/spikes/fixture_dir.dart';
import 'package:switchloft/spikes/thread/jump_report.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';
import 'package:switchloft/spikes/thread/thread_source.dart';
import 'package:window_manager/window_manager.dart';

import 'spike_support.dart';

const _shot = ValueKey('shot');

/// Recordings are captured at this share of the window's pixels.
const double _recordScale = 0.75;

/// Days in the 10k chat (2025), some of them without messages.
final _days = [
  DateTime(2025, 1, 1),
  DateTime(2025, 1, 13), // no messages: the next day's first
  DateTime(2025, 2, 14),
  DateTime(2025, 3, 30),
  DateTime(2025, 5, 5),
  DateTime(2025, 6, 21),
  DateTime(2025, 8, 8),
  DateTime(2025, 9, 30),
  DateTime(2025, 11, 11),
  DateTime(2025, 12, 25),
];

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('jumps in the 10k chat: frame timings, then recordings', (
    tester,
  ) async {
    await startApp(tester); // Rust core and the 1280×800 window
    final dir = findFixtureDir();
    expect(dir, isNotNull, reason: 'run `just fixtures` first');
    await tester.pumpWidget(
      MaterialApp(
        debugShowCheckedModeBanner: false,
        theme: switchloftTheme(Brightness.light),
        builder: (context, child) => RepaintBoundary(key: _shot, child: child),
        home: ThreadSpikeScreen(
          source: BridgeThreadSource(dir!),
          random: math.Random(2026),
        ),
      ),
    );
    await pumpUntil(
      tester,
      () => find.byType(ThreadSpikeScreen).evaluate().isNotEmpty,
    );
    final state = tester.state<ThreadSpikeScreenState>(
      find.byType(ThreadSpikeScreen),
    );
    final controller = state.controller;
    await pumpUntil(tester, () => controller.length > 0);

    // macOS draws far fewer frames for covered windows, and almost none
    // while the display is off or the screen is locked. Keep this window
    // on top, and run this with the screen awake.
    final window = WindowManager.instance.getCurrent();
    window
      ?..isAlwaysOnTop = true
      ..show()
      ..focus();
    addTearDown(() => window?.isAlwaysOnTop = false);
    await pumpFor(tester);

    // Real frames from here: the engine schedules them, not the test.
    binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
    Future<void> wait(int ms) =>
        Future<void>.delayed(Duration(milliseconds: ms));
    final view = tester.view;
    final refreshRate = view.display.refreshRate;
    final step = 6000 / (refreshRate > 0 ? refreshRate : 60);

    // 1. Frame timings.

    /// The frames from [action] until the highlight has faded. The engine
    /// sends timings in batches about once a second, and draws nothing
    /// while idle, so waiting after the fade collects them all.
    /// How long each jump took from the call to the new lists, in ms: the
    /// bridge round trip, and the Dart work.
    final waits = <int>[];
    Future<JumpRun> timed(
      Future<void> Function() action, {
      bool isJump = true,
    }) async {
      final timings = <FrameTiming>[];
      void collect(List<FrameTiming> batch) => timings.addAll(batch);
      SchedulerBinding.instance.addTimingsCallback(collect);
      try {
        final watch = Stopwatch()..start();
        await action();
        if (isJump) waits.add(watch.elapsedMilliseconds);
        await wait(1700 + 1300);
      } finally {
        SchedulerBinding.instance.removeTimingsCallback(collect);
      }
      return JumpRun.fromTimings(timings);
    }

    int? quotedPk() => [
      ...controller.newer,
      ...controller.older,
    ].map((m) => m.reply?.pk).nonNulls.firstOrNull;

    await wait(1500); // let earlier frames' timings go by
    final random = <JumpRun>[];
    final quote = <JumpRun>[];
    final latest = <JumpRun>[];
    final date = <JumpRun>[];
    for (var i = 0; i < 20; i++) {
      random.add(await timed(state.jumpToRandom));
      expect(controller.target, isNotNull);
      if (i < 10) {
        final pk = quotedPk();
        expect(pk, isNotNull, reason: 'a quote among 101 messages');
        quote.add(await timed(() => controller.jumpTo(pk!)));
        expect(controller.target, pk);
      }
      if (i < 5) {
        latest.add(await timed(state.scrollToLatest, isJump: false));
      }
    }
    for (final day in _days) {
      date.add(await timed(() => state.jumpToDay(day)));
    }
    expect(controller.error, isNull);

    // Paging both ways after a jump: up 20 viewports, then down 40.
    await controller.jumpTo(5000);
    await wait(2000);
    final height = state.scrollController.position.viewportDimension;
    final paging = await timed(() async {
      await _scrollBy(state, 20 * height, step);
      await _scrollBy(state, -40 * height, step);
    }, isJump: false);
    expect(controller.older.last.pk, lessThan(4950), reason: 'paged older');
    expect(controller.newer.last.pk, greaterThan(5050), reason: 'newer');

    final kinds = [
      JumpKind('Random message', random),
      JumpKind('Quoted message', quote),
      JumpKind('Date', date),
      JumpKind('Back to the latest', latest),
      JumpKind('Paging after a jump (one run)', [paging]),
    ];

    // 2. Recordings, each from a settled screen.
    final recordings = <String, List<Map<String, Object>>>{};
    Future<void> record(
      String name,
      Future<void> Function() action, {
      int ms = 3000,
    }) async {
      final boundary = tester.renderObject<RenderRepaintBoundary>(
        find.byKey(_shot),
      );
      final frames = <Map<String, Object>>[];
      final watch = Stopwatch()..start();
      var acted = false;
      unawaited(
        Future<void>.delayed(
          const Duration(milliseconds: 400),
          action,
        ).whenComplete(() => acted = true),
      );
      while (!acted || watch.elapsedMilliseconds < ms) {
        final image = await boundary.toImage(pixelRatio: _recordScale);
        final at = watch.elapsedMilliseconds;
        final png = await image.toByteData(format: ui.ImageByteFormat.png);
        image.dispose();
        frames.add({'ms': at, 'png': base64Encode(png!.buffer.asUint8List())});
      }
      recordings[name] = frames;
    }

    Future<void> settle() async {
      await pumpFor(tester, const Duration(milliseconds: 2000));
    }

    // Jump to a date with the date picker, from the newest messages.
    await controller.showLatest();
    await settle();
    await record('p0-11-date', () async {
      await tester.tap(find.byKey(const ValueKey('jump-date')));
      await pumpUntil(
        tester,
        () => find.byType(DatePickerDialog).evaluate().isNotEmpty,
      );
      await pumpFor(tester, const Duration(milliseconds: 600));
      await tester.tap(
        find.descendant(
          of: find.byType(DatePickerDialog),
          matching: find.text('15'),
        ),
      );
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.text('OK'));
      await pumpUntil(tester, () => controller.target != null);
    }, ms: 4500);
    expect(controller.target, isNotNull);

    // Tap a quote: first jump so that a reply is in view, untimed.
    final reply = [
      ...controller.newer,
      ...controller.older,
    ].firstWhere((m) => m.reply?.pk != null);
    await controller.jumpTo(reply.pk);
    await settle();
    await record('p0-11-quote', () async {
      await tester.tap(find.byKey(ValueKey('quote-${reply.pk}')));
      await pumpUntil(tester, () => controller.target == reply.reply!.pk);
    });

    await record('p0-11-random', () async {
      await tester.tap(find.byKey(const ValueKey('jump-random')));
      await pumpUntil(tester, () => controller.target != reply.reply!.pk);
    });

    // Back to the latest after a far jump.
    if (controller.live) await controller.jumpTo(5000);
    await settle();
    await record('p0-11-latest', () async {
      await tester.tap(find.byKey(const ValueKey('scroll-latest')));
      await pumpUntil(tester, () => controller.target == null);
    });

    // R7: a day after the last message.
    await settle();
    await record('p0-11-no-messages', () async {
      await tester.tap(find.byKey(const ValueKey('jump-date')));
      await pumpUntil(
        tester,
        () => find.byType(DatePickerDialog).evaluate().isNotEmpty,
      );
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byTooltip('Next month'));
      await pumpFor(tester, const Duration(milliseconds: 600));
      await tester.tap(
        find.descendant(
          of: find.byType(DatePickerDialog),
          matching: find.text('1'),
        ),
      );
      await pumpFor(tester, const Duration(milliseconds: 400));
      await tester.tap(find.text('OK'));
      await pumpUntil(
        tester,
        () => find
            .byKey(const ValueKey('no-messages-notice'))
            .evaluate()
            .isNotEmpty,
      );
    }, ms: 4500);

    binding.reportData = {
      'jump_report': jumpTimingsMarkdown(kinds, refreshRate: refreshRate),
      'refresh_rate': refreshRate,
      'window':
          '${view.physicalSize.width ~/ view.devicePixelRatio}'
          '×${view.physicalSize.height ~/ view.devicePixelRatio} logical '
          'px at ${view.devicePixelRatio}×',
      'paging_step': step,
      'jump_waits': waits,
      'recording_scale': _recordScale,
      'recordings': recordings,
    };
  }, timeout: const Timeout(Duration(minutes: 20)));
}

/// Scrolls [distance] pixels (positive is up, toward older messages),
/// [step] pixels a frame, waiting at an end for the next page. Stops early
/// at the oldest or newest message.
Future<void> _scrollBy(
  ThreadSpikeScreenState state,
  double distance,
  double step,
) {
  final finished = Completer<void>();
  final signed = distance.sign * step.abs();
  var left = distance.abs();
  void onFrame(Duration _) {
    final scroll = state.scrollController;
    final controller = state.controller;
    if (!state.mounted || left <= 0) {
      finished.complete();
      return;
    }
    final position = scroll.position;
    final target = (position.pixels + signed).clamp(
      position.minScrollExtent,
      position.maxScrollExtent,
    );
    final atEnd = signed > 0
        ? controller.reachedOldest
        : controller.reachedNewest;
    if (target == position.pixels && atEnd) {
      finished.complete();
      return;
    }
    left -= (target - position.pixels).abs();
    scroll.jumpTo(target);
    SchedulerBinding.instance.scheduleFrameCallback(onFrame);
  }

  SchedulerBinding.instance.scheduleFrameCallback(onFrame);
  return finished.future;
}
