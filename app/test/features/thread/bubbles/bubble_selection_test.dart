// Spec M3-11, R11: selecting and copying a bubble's text, as P0-12 (#13)
// decided: each bubble on its own, with Copy for the whole message. The
// clipboard is mocked. AC5's manual check on macOS is in the PR.
import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

/// Desktop platforms, where copying is Cmd+C (macOS) or Ctrl+C.
const _desktop = TargetPlatformVariant({
  TargetPlatform.macOS,
  TargetPlatform.windows,
});

const _first = 'First *message*, in bold';
const _second = 'The second one';
const _third = '@15550000003 مرحبا';

void main() {
  /// Texts written to the clipboard, in order.
  late List<String> copied;

  setUp(() => copied = []);

  Future<void> pumpBubbles(WidgetTester tester) async {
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
    await tester.pumpWidget(
      MaterialApp(
        theme: switchloftTheme(Brightness.light),
        localizationsDelegates: appLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: Scaffold(
          body: Column(
            children: [
              TextBubble(
                message: fakeMessage(pk: 1, body: _first, senderName: 'Sara'),
                maxWidth: 400,
              ),
              TextBubble(
                message: fakeMessage(
                  pk: 2,
                  body: _second,
                  senderName: 'Sara',
                  quoted: const QuotedDto(
                    senderName: 'Omar',
                    body: 'the quoted text',
                    kind: MessageKindDto.text,
                  ),
                ),
                maxWidth: 400,
              ),
              TextBubble(
                message: fakeMessage(
                  pk: 3,
                  body: _third,
                  fromMe: true,
                  mentions: const [
                    PersonDto(id: '15550000003@c.us', displayName: 'Omar'),
                  ],
                ),
                maxWidth: 400,
              ),
            ],
          ),
        ),
      ),
    );
    await tester.pump();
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

  testWidgets('a drag selects within one bubble only, without its quote', (
    tester,
  ) async {
    await pumpBubbles(tester);
    await drag(
      tester,
      bubbleRect(tester, 2).topLeft + const Offset(2, 2),
      bubbleRect(tester, 3).bottomRight - const Offset(2, 2),
    );
    await pressCopy(tester);
    expect(copied, [_second]);
  }, variant: _desktop);

  testWidgets('a drag over a whole bubble copies its text as shown, without '
      'sender, time or the isolates around a mention', (tester) async {
    await pumpBubbles(tester);
    final box = bubbleRect(tester, 1);
    await drag(
      tester,
      box.topLeft + const Offset(2, 2),
      box.bottomRight - const Offset(2, 2),
    );
    await pressCopy(tester);
    expect(copied, ['First message, in bold']);

    copied.clear();
    final own = bubbleRect(tester, 3);
    await drag(
      tester,
      own.topLeft + const Offset(2, 2),
      own.bottomRight - const Offset(2, 2),
    );
    await pressCopy(tester);
    expect(copied, ['@Omar مرحبا']);
  }, variant: _desktop);

  testWidgets('right-click, Copy copies the whole message as sent, with its '
      'markers', (tester) async {
    await pumpBubbles(tester);
    await tester.tapAt(
      tester.getCenter(body(1)),
      buttons: kSecondaryMouseButton,
      kind: PointerDeviceKind.mouse,
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Copy'));
    await tester.pumpAndSettle();
    expect(copied, [_first]);
  }, variant: _desktop);

  testWidgets('Cmd/Ctrl+C on a clicked bubble copies the whole message', (
    tester,
  ) async {
    await pumpBubbles(tester);
    await tester.tapAt(
      tester.getCenter(body(2)),
      kind: PointerDeviceKind.mouse,
    );
    await tester.pumpAndSettle();
    await pressCopy(tester);
    expect(copied, [_second]);
  }, variant: _desktop);
}
