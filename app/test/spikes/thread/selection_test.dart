import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/spikes/thread/bubbles.dart';
import 'package:switchloft/spikes/thread/selection/thread_selection.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';

import 'fake_thread_source.dart';

// P0-12 (#13): selecting and copying text in the thread spike, in both
// selection modes. The clipboard is mocked.

/// Desktop platforms, where copying is Cmd+C (macOS) or Ctrl+C.
const _desktop = TargetPlatformVariant({
  TargetPlatform.macOS,
  TargetPlatform.windows,
});

void main() {
  /// Texts written to the clipboard, in order.
  late List<String> copied;

  setUp(() => copied = []);

  Future<ThreadSpikeScreenState> pumpThread(
    WidgetTester tester,
    SelectionMode mode,
  ) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        copied.add((call.arguments as Map)['text'] as String);
      }
      if (call.method == 'Clipboard.hasStrings') return {'value': false};
      return null;
    });
    addTearDown(
      () => messenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    // pk 99 quotes pk 97; pks 98 and 100 show their sender's number.
    await tester.pumpWidget(
      MaterialApp(
        home: ThreadSpikeScreen(
          source: FakeThreadSource(100, quotes: const {99: 97}),
          selectionMode: mode,
        ),
      ),
    );
    await tester.pump();
    await tester.pump();
    return tester.state<ThreadSpikeScreenState>(find.byType(ThreadSpikeScreen));
  }

  Finder body(int pk) => find.byKey(ValueKey('body-$pk'));

  /// The bubble's box, around its sender, quote, text and time.
  Rect bubbleRect(WidgetTester tester, int pk) => tester.getRect(
    find.ancestor(of: body(pk), matching: find.byType(DecoratedBox)).first,
  );

  /// Drags the mouse from [from] to [to], as a user selecting text.
  Future<void> drag(WidgetTester tester, Offset from, Offset to) async {
    final gesture = await tester.startGesture(
      from,
      kind: PointerDeviceKind.mouse,
    );
    await tester.pump();
    await gesture.moveTo(Offset.lerp(from, to, 0.5)!);
    await tester.pump();
    await gesture.moveTo(to);
    await tester.pump();
    await gesture.up();
    await tester.pumpAndSettle();
  }

  /// Presses Cmd+C on macOS and Ctrl+C elsewhere.
  Future<void> pressCopy(WidgetTester tester) async {
    final modifier = defaultTargetPlatform == TargetPlatform.macOS
        ? LogicalKeyboardKey.meta
        : LogicalKeyboardKey.control;
    await tester.sendKeyDownEvent(modifier);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
    await tester.sendKeyUpEvent(modifier);
    await tester.pumpAndSettle();
  }

  /// True when [text] has no sender number, quoted text or time in it.
  bool hasNoMetadata(String text) =>
      !text.contains('+2222222220') &&
      !text.contains('Message 97') &&
      !RegExp(r'\d\d:\d\d').hasMatch(text);

  final body98 = textMessage(98).body;
  final body99 = textMessage(99).body;
  final body100 = textMessage(100).body;

  group('selection (P0-12)', () {
    testWidgets('mode A: copying a drag across three bubbles leaves out '
        'senders, quotes and times (R1, R2, AC1)', (tester) async {
      await pumpThread(tester, SelectionMode.area);
      await drag(
        tester,
        bubbleRect(tester, 98).topLeft + const Offset(2, 2),
        bubbleRect(tester, 100).bottomRight - const Offset(2, 2),
      );
      await pressCopy(tester);
      expect(copied, hasLength(1));
      expect(copied.single, contains(body98));
      expect(copied.single, contains(body99));
      expect(copied.single, contains(body100));
      expect(hasNoMetadata(copied.single), isTrue, reason: copied.single);
    }, variant: _desktop);

    testWidgets('mode A: the copied text is oldest first, with one line '
        'break between bubbles (R4)', (tester) async {
      await pumpThread(tester, SelectionMode.area);
      await drag(
        tester,
        tester.getTopLeft(body(98)),
        tester.getBottomRight(body(100)) - const Offset(1, 1),
      );
      await pressCopy(tester);
      expect(copied, ['$body98\n$body99\n$body100']);
    }, variant: _desktop);

    testWidgets('mode A: the context menu copies the selection (R3)', (
      tester,
    ) async {
      await pumpThread(tester, SelectionMode.area);
      await drag(
        tester,
        tester.getTopLeft(body(99)),
        tester.getBottomRight(body(100)) - const Offset(1, 1),
      );
      await tester.tapAt(
        tester.getCenter(body(99)),
        buttons: kSecondaryMouseButton,
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(copied, ['$body99\n$body100']);
    }, variant: _desktop);

    testWidgets('mode B: a drag selects within one bubble only, without its '
        'quote (R1, R2, AC1)', (tester) async {
      await pumpThread(tester, SelectionMode.perBubble);
      await drag(
        tester,
        bubbleRect(tester, 99).topLeft + const Offset(2, 2),
        bubbleRect(tester, 100).bottomRight - const Offset(2, 2),
      );
      await pressCopy(tester);
      expect(copied, [body99]);
    }, variant: _desktop);

    testWidgets('mode B: a drag over a whole bubble copies its text without '
        'sender or time (R2, AC1)', (tester) async {
      await pumpThread(tester, SelectionMode.perBubble);
      final box = bubbleRect(tester, 100);
      await drag(
        tester,
        box.topLeft + const Offset(2, 2),
        box.bottomRight - const Offset(2, 2),
      );
      await pressCopy(tester);
      expect(copied, [body100]);
    }, variant: _desktop);

    testWidgets('mode B: right-click, Copy copies the whole message (R5, '
        'AC3)', (tester) async {
      await pumpThread(tester, SelectionMode.perBubble);
      await tester.tapAt(
        tester.getCenter(body(100)),
        buttons: kSecondaryMouseButton,
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Copy'));
      await tester.pumpAndSettle();
      expect(copied, [body100]);
    }, variant: _desktop);

    testWidgets('mode B: Cmd/Ctrl+C on a clicked bubble copies the whole '
        'message (R5)', (tester) async {
      await pumpThread(tester, SelectionMode.perBubble);
      await tester.tapAt(
        tester.getCenter(body(98)),
        kind: PointerDeviceKind.mouse,
      );
      await tester.pumpAndSettle();
      await pressCopy(tester);
      expect(copied, [body98]);
    }, variant: _desktop);

    testWidgets('the toolbar switches between one selection area and one '
        'per bubble (R1)', (tester) async {
      final state = await pumpThread(tester, SelectionMode.area);
      final aroundThread = find.ancestor(
        of: find.byType(CustomScrollView),
        matching: find.byType(SelectionArea),
      );
      expect(aroundThread, findsOneWidget);
      expect(find.byType(SelectionArea), findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('selection-mode')));
      await tester.pumpAndSettle();
      expect(state.selectionMode, SelectionMode.perBubble);
      expect(aroundThread, findsNothing);
      expect(
        find.ancestor(of: body(100), matching: find.byType(SelectionArea)),
        findsOneWidget,
      );
      expect(
        find.byType(SelectionArea).evaluate().length,
        greaterThan(3),
        reason: 'one per bubble on screen',
      );
    });

    for (final mode in SelectionMode.values) {
      testWidgets('${mode.name}: copying a mention leaves out its direction '
          'marks (P0-13)', (tester) async {
        final messenger = tester.binding.defaultBinaryMessenger;
        messenger.setMockMethodCallHandler(SystemChannels.platform, (
          call,
        ) async {
          if (call.method == 'Clipboard.setData') {
            copied.add((call.arguments as Map)['text'] as String);
          }
          return null;
        });
        addTearDown(
          () =>
              messenger.setMockMethodCallHandler(SystemChannels.platform, null),
        );
        await tester.pumpWidget(
          MaterialApp(
            home: Scaffold(
              body: ThreadSelection(
                mode: mode,
                child: ListView(
                  children: [
                    MessageBubble(
                      message: textMessage(
                        1,
                        body: 'Hi @22222222202 there',
                        fromMe: false,
                      ),
                      maxWidth: 400,
                    ),
                  ],
                ),
              ),
            ),
          ),
        );
        await drag(
          tester,
          tester.getTopLeft(body(1)) + const Offset(1, 1),
          tester.getBottomRight(body(1)) - const Offset(1, 1),
        );
        await pressCopy(tester);
        expect(copied, ['Hi @22222222202 there']);
      }, variant: _desktop);
    }

    testWidgets('the screen opens with selection per bubble, the default '
        'after the macOS evaluation (R5)', (tester) async {
      await tester.pumpWidget(
        MaterialApp(home: ThreadSpikeScreen(source: FakeThreadSource(10))),
      );
      await tester.pump();
      await tester.pump();
      final state = tester.state<ThreadSpikeScreenState>(
        find.byType(ThreadSpikeScreen),
      );
      expect(state.selectionMode, SelectionMode.perBubble);
    });

    testWidgets('switching the mode keeps the scroll offset, both ways (R1)', (
      tester,
    ) async {
      final state = await pumpThread(tester, SelectionMode.area);
      state.scrollController.jumpTo(300);
      await tester.pumpAndSettle();
      for (final mode in [SelectionMode.perBubble, SelectionMode.area]) {
        await tester.tap(find.byKey(const ValueKey('selection-mode')));
        await tester.pumpAndSettle();
        expect(state.selectionMode, mode);
        expect(state.scrollController.position.pixels, 300);
      }
    });
  });
}
