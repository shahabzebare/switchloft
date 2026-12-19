// Frame timings of the thread spike scrolling the 10k chat (spec P0-10, R11,
// AC5). Run with `just spike-thread-perf`: a profile build driven by
// `flutter drive`; test_driver/spike_driver.dart writes the numbers into
// docs/spikes/P0-10-thread.md on the host.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';
import 'package:window_manager/window_manager.dart';

import 'spike_support.dart';

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'scrolls the 10k chat to the oldest message and back, measuring frames',
    (tester) async {
      await startApp(tester); // Rust core and the 1280×800 window
      // The same app on a core that sends nothing, so it adds no rebuilds.
      await tester.pumpWidget(
        ProviderScope(
          overrides: [coreApiProvider.overrideWithValue(FakeCoreApi())],
          child: const SwitchloftApp(),
        ),
      );
      await pumpFor(tester);
      await tester.tap(find.byKey(const ValueKey('spikes')));
      await pumpUntil(
        tester,
        () => find.byKey(const ValueKey('spike-thread')).evaluate().isNotEmpty,
      );
      await pumpFor(tester); // let the page slide in before tapping
      await tester.tap(find.byKey(const ValueKey('spike-thread')));
      await pumpUntil(
        tester,
        () => find.byType(ThreadSpikeScreen).evaluate().isNotEmpty,
      );
      final state = tester.state<ThreadSpikeScreenState>(
        find.byType(ThreadSpikeScreen),
      );
      await pumpUntil(tester, () => state.controller.messages.isNotEmpty);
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

      // Real frames from here: the engine schedules them, not the test.
      binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
      final view = tester.view;
      final started = DateTime.now();
      final report = await state.runAutoScroll();
      final took = DateTime.now().difference(started);

      expect(state.controller.reachedOldest, isTrue);
      expect(state.controller.messages, hasLength(10000));
      expect(report.frames, greaterThan(1000));
      binding.reportData = {
        'frame_report': report.toMarkdown(
          refreshRate: view.display.refreshRate,
        ),
        'refresh_rate': view.display.refreshRate,
        'window':
            '${view.physicalSize.width ~/ view.devicePixelRatio}'
            '×${view.physicalSize.height ~/ view.devicePixelRatio} logical '
            'px at ${view.devicePixelRatio}× ',
        'seconds': took.inSeconds,
        'frames_per_second': report.frames * 1000 / took.inMilliseconds,
      };
    },
    timeout: const Timeout(Duration(minutes: 20)),
  );
}
