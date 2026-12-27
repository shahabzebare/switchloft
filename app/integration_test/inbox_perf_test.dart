// Frame timings of the inbox scrolling 2,000 chats, 50 a page (spec M3-09,
// AC5), with the P0-10 thread spike's method. Run with `just inbox-perf`: a
// profile build driven by `flutter drive`; test_driver/spike_driver.dart
// prints the numbers and writes them to app/build/inbox-perf/.
//
// The app's real UI on a FakeCoreApi: adding a server stores its key in
// the OS keychain, so the run against waha-mock is the owner's (AC5).
import 'dart:async';

import 'package:flutter/scheduler.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/spikes/thread/frame_report.dart';
import 'package:window_manager/window_manager.dart';

import 'inbox_support.dart';
import 'spike_support.dart';

/// How many chats the list scrolls through.
const _chats = 2000;

/// Moves [position] by [step] pixels at the start of every frame until
/// [done]. At the end of the loaded pages it waits for the next one.
Future<void> _scrollEachFrame(
  ScrollPosition position,
  double step,
  bool Function() done,
) {
  final finished = Completer<void>();
  void onFrame(Duration _) {
    if (done()) {
      finished.complete();
      return;
    }
    final target = (position.pixels + step).clamp(
      position.minScrollExtent,
      position.maxScrollExtent,
    );
    if (target != position.pixels) position.jumpTo(target);
    SchedulerBinding.instance.scheduleFrameCallback(onFrame);
  }

  SchedulerBinding.instance.scheduleFrameCallback(onFrame);
  return finished.future;
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('scrolls 2,000 chats to the end and back, measuring frames', (
    tester,
  ) async {
    await startApp(tester); // the Rust core and the 1280×800 window
    final core = FakeCoreApi(
      chats: inboxSampleChats(_chats, now: DateTime.now()),
      sessions: inboxSampleSessions,
    );
    await tester.pumpWidget(
      ProviderScope(
        overrides: [coreApiProvider.overrideWithValue(core)],
        child: const SwitchloftApp(),
      ),
    );
    await pumpUntil(
      tester,
      () => find.byKey(const ValueKey('inbox-list-view')).evaluate().isNotEmpty,
    );
    await pumpFor(tester);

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

    final container = ProviderScope.containerOf(
      tester.element(find.byType(InboxPage)),
    );
    InboxState inbox() => container.read(inboxControllerProvider);
    final position = tester
        .state<ScrollableState>(
          find.descendant(
            of: find.byKey(const ValueKey('inbox-list-view')),
            matching: find.byType(Scrollable),
          ),
        )
        .position;

    // Real frames from here: the engine schedules them, not the test.
    binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
    final view = tester.view;
    final rate = view.display.refreshRate > 0 ? view.display.refreshRate : 60;
    final step = 6000 / rate; // 6,000 px a second
    final timings = <FrameTiming>[];
    void collect(List<FrameTiming> batch) => timings.addAll(batch);
    SchedulerBinding.instance.addTimingsCallback(collect);
    final started = DateTime.now();
    try {
      await _scrollEachFrame(
        position,
        step,
        () =>
            !inbox().hasMore && position.pixels >= position.maxScrollExtent - 1,
      );
      await _scrollEachFrame(
        position,
        -step,
        () => position.pixels <= position.minScrollExtent + 1,
      );
      // Timings arrive in batches; wait for the last one.
      await Future<void>.delayed(const Duration(milliseconds: 500));
    } finally {
      SchedulerBinding.instance.removeTimingsCallback(collect);
    }
    final took = DateTime.now().difference(started);
    final report = FrameReport.fromTimings(timings);

    expect(inbox().entries, hasLength(_chats));
    expect(core.inboxQueries, hasLength(_chats ~/ 50));
    expect(report.frames, greaterThan(100));
    binding.reportData = {
      'inbox_frame_report': report.toMarkdown(refreshRate: rate.toDouble()),
      'refresh_rate': rate,
      'window':
          '${view.physicalSize.width ~/ view.devicePixelRatio}'
          '×${view.physicalSize.height ~/ view.devicePixelRatio} logical '
          'px at ${view.devicePixelRatio}× ',
      'seconds': took.inSeconds,
      'frames_per_second': report.frames * 1000 / took.inMilliseconds,
      'chats': _chats,
      'pages': core.inboxQueries.length,
    };
  }, timeout: const Timeout(Duration(minutes: 20)));
}
