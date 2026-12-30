// Jumps in a 10,000-message chat (spec M3-10, AC2): to a date six months
// back with the header's button, then to a quoted message, each shown and
// highlighted, and then paging works both ways without moving what shows.
// Run with `just thread-jump`. On a FakeCoreApi, as AC2's note says: the
// quoted message is reached through jumpToMessage until #74 draws quotes.
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';
import 'package:switchloft/features/thread/ui/jump_to_date.dart';
import 'package:switchloft/features/thread/ui/thread_view.dart';

import 'spike_support.dart';
import 'thread_support.dart';

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('jumps to a date six months back and to a quoted message, '
      'then pages both ways', (tester) async {
    final history = threadSampleHistory(10000);
    final now = DateTime.now();
    final day = DateTime(now.year, now.month - 6, now.day);
    // The header's button, with the picker answering for the user.
    final core = await openSampleThread(
      tester,
      history,
      overrides: [
        threadDatePickerProvider.overrideWithValue((_, _) async => day),
      ],
    );
    final dayTs = day.millisecondsSinceEpoch ~/ 1000;
    final first = history.firstWhere((m) => m.ts >= dayTs);

    await tester.tap(find.byKey(const ValueKey('jump-to-date')));
    await pumpUntil(tester, () => threadState(tester).highlighted == first.pk);
    await pumpFor(tester, const Duration(milliseconds: 300));
    expect(shownMessages(tester).map((s) => s.pk), contains(first.pk));
    expect(find.byKey(ValueKey('highlight-${first.pk}')), findsOneWidget);
    expect(core.messageAtOrAfterCalls.single.ts, dayTs);

    // A quoted message of a reply that shows, out of the loaded window.
    final window = threadState(tester).window;
    final quoted = history
        .where((m) => m.quoted?.msg != null && m.pk > first.pk + 500)
        .first
        .quoted!
        .msg!;
    final target = history.firstWhere((m) => m.msgId == quoted.msgId);
    expect(window.contains(target.pk), isFalse);
    final result = await jumpAndTell(
      tester.element(find.byType(ThreadView)),
      threadController(tester).jumpToMessage(quoted),
    );
    expect(result, JumpResult.jumped);
    await pumpFor(tester, const Duration(milliseconds: 300));
    expect(shownMessages(tester).map((s) => s.pk), contains(target.pk));
    expect(find.byKey(ValueKey('highlight-${target.pk}')), findsOneWidget);
    await pumpFor(tester, const Duration(seconds: 2));
    expect(find.byKey(ValueKey('highlight-${target.pk}')), findsNothing);

    // Paging both ways, with nothing that shows moving.
    final watch = PageWatch(tester);
    addTearDown(watch.close);
    binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
    final position = threadPosition(tester);
    final oldest = threadState(tester).window.oldest!.pk;
    await scrollEachFrame(
      position,
      40,
      () => threadState(tester).window.oldest!.pk < oldest - 100,
      watch: watch,
    );
    final newest = threadState(tester).window.newest!.pk;
    await scrollEachFrame(
      position,
      -40,
      () => threadState(tester).window.newest!.pk > newest + 100,
      watch: watch,
    );
    await pumpFor(tester, const Duration(milliseconds: 300));
    expect(watch.moves, isNotEmpty);
    expect(
      watch.moves.every((move) => move < 0.5),
      isTrue,
      reason: '${watch.moves}',
    );
  }, timeout: const Timeout(Duration(minutes: 5)));
}
