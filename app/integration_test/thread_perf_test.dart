// Frame timings of the thread scrolling a 10,000-message chat to its oldest
// message and back (spec M3-10, AC1), with the P0-10 spike's method. Run
// with `just thread-perf`: a profile build driven by `flutter drive`;
// test_driver/spike_driver.dart prints the numbers and writes them to
// app/build/thread-perf/.
//
// The app's real UI on a FakeCoreApi that pages 10,000 generated messages
// (two years of one chat, with replies). It also checks that the first
// message that shows stays where it is at every page load, drop and
// re-anchor (R2, R9). The same scroll on the real core against waha-mock
// is the owner's: adding a server stores its key in the OS keychain.
import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:switchloft/core/perf/frame_report.dart';
import 'package:switchloft/features/thread/state/message_window.dart';

import 'thread_support.dart';

/// How many messages the chat has.
const _messages = 10000;

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('scrolls 10,000 messages to the oldest and back, measuring '
      'frames, and nothing that shows moves at a page load', (tester) async {
    final core = await openSampleThread(tester, threadSampleHistory(_messages));
    final position = threadPosition(tester);
    final watch = PageWatch(tester);
    addTearDown(watch.close);

    // Real frames from here: the engine schedules them, not the test.
    binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
    final view = tester.view;
    final rate = view.display.refreshRate > 0 ? view.display.refreshRate : 60;
    final step = 6000 / rate; // 6,000 px a second
    final timings = <FrameTiming>[];
    void collect(List<FrameTiming> batch) => timings.addAll(batch);
    SchedulerBinding.instance.addTimingsCallback(collect);
    final started = DateTime.now();
    var most = 0;
    try {
      await scrollEachFrame(position, step, () {
        final window = threadState(tester).window;
        if (window.length > most) most = window.length;
        return window.reachedOldest &&
            position.pixels >= position.maxScrollExtent - 1;
      }, watch: watch);
      await scrollEachFrame(position, -step, () {
        final window = threadState(tester).window;
        if (window.length > most) most = window.length;
        return window.reachedNewest &&
            position.pixels <= position.minScrollExtent + 1;
      }, watch: watch);
      // Timings arrive in batches; wait for the last one.
      await Future<void>.delayed(const Duration(milliseconds: 500));
    } finally {
      SchedulerBinding.instance.removeTimingsCallback(collect);
    }
    final took = DateTime.now().difference(started);
    final report = FrameReport.fromTimings(timings);
    final moved = watch.moves.fold<double>(0, (a, b) => a > b ? a : b);

    expect(report.frames, greaterThan(100));
    expect(most, lessThanOrEqualTo(kMessageWindowCap));
    expect(watch.moves, isNotEmpty);
    expect(moved, lessThan(0.5), reason: 'the first visible message moved');
    binding.reportData = {
      'thread_frame_report': report.toMarkdown(refreshRate: rate.toDouble()),
      'refresh_rate': rate,
      'window':
          '${view.physicalSize.width ~/ view.devicePixelRatio}'
          '×${view.physicalSize.height ~/ view.devicePixelRatio} logical '
          'px at ${view.devicePixelRatio}× ',
      'seconds': took.inSeconds,
      'frames_per_second': report.frames * 1000 / took.inMilliseconds,
      'messages': _messages,
      'pages': core.messagesCalls.length,
      'layout_changes': watch.moves.length,
      'most_held': most,
      'largest_move': moved,
    };
  }, timeout: const Timeout(Duration(minutes: 20)));
}
