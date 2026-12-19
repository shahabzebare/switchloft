// The thread spike against the real 10k fixture chat through the Rust spike
// API (spec P0-10, AC1). Run with `just spike-thread-test` (macOS).
import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/spikes/fixture_dir.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';
import 'package:switchloft/spikes/thread/thread_source.dart';

import 'spike_support.dart';

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'scrolls to the oldest of 10k messages, and no older page moves the '
    'messages on screen (R2, R3, R4, AC1)',
    (tester) async {
      await startApp(tester); // Rust core and the 1280×800 window
      final dir = findFixtureDir();
      expect(dir, isNotNull, reason: 'run `just fixtures` before this test');
      final source = GatedSource(BridgeThreadSource(dir!));
      await tester.pumpWidget(
        MaterialApp(
          theme: switchloftTheme(Brightness.light),
          home: ThreadSpikeScreen(source: source),
        ),
      );
      final state = tester.state<ThreadSpikeScreenState>(
        find.byType(ThreadSpikeScreen),
      );
      await pumpUntil(
        tester,
        () =>
            state.controller.messages.isNotEmpty ||
            state.controller.error != null,
      );
      expect(state.controller.error, isNull, reason: 'fixture folder: $dir');
      final scroll = state.scrollController;

      var pages = 1;
      var largestMove = 0.0;
      final problems = <String>[];
      while (!state.controller.reachedOldest) {
        // Scroll up by half a screen while no page is out. R3 asks for the
        // next page 1.5 screens before the top, so it lands before the user
        // gets there. (Jumping on while a page is held could pass the top,
        // where the list's estimated height is still too big; macOS's
        // bouncing scroll then springs back, which isn't what R4 is about.)
        if (!state.controller.loading) {
          final position = scroll.position;
          scroll.jumpTo(
            math.min(
              position.pixels + position.viewportDimension * 0.5,
              position.maxScrollExtent,
            ),
          );
          await tester.pump();
          if (scroll.position.pixels > scroll.position.maxScrollExtent + 0.5) {
            problems.add(
              'overscrolled at ${state.controller.messages.length} messages',
            );
          }
        }
        if (!state.controller.loading) continue;

        // A page is out. Hold it, note where everything is, then let it in.
        await pumpUntil(tester, () => source.holding);
        final before = bubblesOnScreen(tester);
        final pixels = scroll.position.pixels;
        final max = scroll.position.maxScrollExtent;
        final count = state.controller.messages.length;
        expect(before, isNotEmpty);

        // Wait for the page to land. The screen may ask for the next page in
        // the same frame; that one waits at the gate.
        source.release();
        // 10,000 is 200 full pages, so the last request is an empty page
        // that only marks the oldest message as reached.
        await pumpUntil(
          tester,
          () =>
              state.controller.messages.length > count ||
              state.controller.reachedOldest,
        );
        await tester.pump();
        if (state.controller.messages.length == count) break;

        final after = bubblesOnScreen(tester);
        var moved = 0.0;
        for (final MapEntry(key: pk, value: place) in before.entries) {
          if (after[pk] case final now?) {
            moved = math.max(moved, (now - place).distance);
          }
        }
        largestMove = math.max(largestMove, moved);
        final pixelsNow = scroll.position.pixels;
        if (moved > 0 || pixelsNow != pixels) {
          problems.add(
            'page ${pages + 1}: moved $moved px; pixels $pixels → $pixelsNow; '
            'max $max → ${scroll.position.maxScrollExtent}; '
            'viewport ${scroll.position.viewportDimension}',
          );
        }
        pages++;
      }

      expect(problems, isEmpty, reason: problems.take(10).join('\n'));
      expect(state.controller.messages, hasLength(10000));
      expect(pages, 200, reason: '10,000 messages in pages of 50');
      // The top's position is an estimate until the oldest items are laid
      // out, so jump until it stops changing.
      for (var i = 0; i < 10; i++) {
        scroll.jumpTo(scroll.position.maxScrollExtent);
        await tester.pump();
      }
      expect(find.byKey(const ValueKey<int>(1)), findsOneWidget);
      debugPrint(
        'AC1: $pages pages loaded; the largest move of a message on screen '
        'when a page arrived: $largestMove px',
      );
    },
    timeout: const Timeout(Duration(minutes: 10)),
  );
}
