// The bubble set in the real macOS app (spec M3-11), on a FakeCoreApi with
// a group chat: every state of a bubble. Run with `just bubble-shots`.
// - AC5 (R11): selection per bubble and Copy, with real gestures and keys
//   in the app's window. The clipboard is intercepted on the platform
//   channel: the check reads what Flutter hands to the system, and never
//   writes to the user's clipboard.
// - The PR's screenshots, in light and dark, English left to right and
//   Arabic right to left: the driver writes the PNGs to
//   app/build/spike-screenshots/.
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';

import 'spike_support.dart';
import 'thread_support.dart';

final ChatRowDto _group = fakeChat(
  pk: 1,
  chatId: '120363000000000001@g.us',
  kind: ChatKindDto.group,
  displayName: 'Project team',
  lastTs: DateTime.now().millisecondsSinceEpoch ~/ 1000,
);

const _sara = PersonDto(id: '15550000002@c.us', displayName: 'Sara');
const _omar = PersonDto(id: '15550000003@c.us', displayName: 'Omar Khalil');
const _layla = PersonDto(id: '15550000004@c.us', displayName: 'ليلى');

/// The message that the selection check copies.
const _selectable = 'Hi @15550000003, the *new* plan is on example.com/plan';

List<MessageDto> _history() {
  final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
  var pk = 0;
  MessageDto message(
    String body, {
    PersonDto? from,
    AckDto ack = AckDto.read,
    List<PersonDto> mentions = const [],
    QuotedDto? quoted,
    bool edited = false,
    bool revoked = false,
    bool failed = false,
    List<ReactionDto> reactions = const [],
    MessageKindDto kind = MessageKindDto.text,
    SystemDto? system,
  }) {
    pk++;
    return fakeMessage(
      pk: pk,
      ts: now - (40 - pk) * 90,
      body: body,
      chatId: _group.chat.chatId,
      fromMe: from == null && system == null,
      senderId: from?.id,
      senderName: from?.displayName ?? '',
      ack: from == null ? ack : null,
      mentions: mentions,
      quoted: quoted,
      edited: edited,
      revoked: revoked,
      failed: failed,
      reactions: reactions,
      kind: system == null ? kind : MessageKindDto.system,
      system: system,
    );
  }

  return [
    message(
      '',
      system: const SystemDto(action: 'join', participants: [_sara, _layla]),
    ),
    message(_selectable, from: _sara, mentions: const [_omar]),
    message(
      'Numbers:\n1. `rent` 1,200\n2. power 90\n> total on the sheet',
      from: _omar,
      reactions: const [
        ReactionDto(emoji: '👍', count: 2, mine: true, people: [_sara]),
      ],
    ),
    message(
      'مرحبا @15550000002، *الاجتماع* غدًا في www.example.sa',
      from: _layla,
      mentions: const [_sara],
    ),
    message(
      'Yes, this one',
      from: _sara,
      quoted: const QuotedDto(
        senderName: 'Omar Khalil',
        body: 'Which photo should we use for the flyer?',
        kind: MessageKindDto.image,
      ),
    ),
    message('Perfect, sending it now', ack: AckDto.device, edited: true),
    message('gone', from: _omar, revoked: true),
    message(
      '',
      system: const SystemDto(action: 'promote', participants: [_omar]),
    ),
    message(
      'A voice note, played',
      ack: AckDto.played,
      kind: MessageKindDto.voice,
    ),
    message('This one did not go', failed: true, ack: AckDto.error),
    message('On its way', ack: AckDto.pending),
  ];
}

Future<String> _capture(WidgetTester tester) async {
  final boundary = tester.renderObject<RenderRepaintBoundary>(
    find.byKey(threadShotKey),
  );
  final image = await boundary.toImage(
    pixelRatio: tester.view.devicePixelRatio,
  );
  final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  return base64Encode(bytes!.buffer.asUint8List());
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('the bubble set: selection per bubble, and screenshots', (
    tester,
  ) async {
    final history = _history();
    await openSampleThread(tester, history, chat: _group);

    // AC5 (R11): copy through Flutter's clipboard channel, intercepted.
    final copied = <String>[];
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') {
        copied.add((call.arguments as Map)['text'] as String);
      }
      if (call.method == 'Clipboard.hasStrings') return {'value': false};
      return null;
    });
    Future<void> pressCopy() async {
      await tester.sendKeyDownEvent(LogicalKeyboardKey.metaLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.metaLeft);
      await pumpFor(tester);
    }

    final selectable = history[1].pk;
    Finder body(int pk) => find.byKey(ValueKey('body-$pk'));
    Rect bubble(int pk) => tester.getRect(
      find.ancestor(of: body(pk), matching: find.byType(DecoratedBox)).first,
    );

    // 1. A drag from the first of three bubbles over the next two selects
    //    within the first only.
    final from = bubble(selectable).topLeft + const Offset(3, 3);
    final to = bubble(history[3].pk).bottomRight - const Offset(3, 3);
    final gesture = await tester.startGesture(
      from,
      kind: PointerDeviceKind.mouse,
    );
    for (var step = 1; step <= 10; step++) {
      await gesture.moveTo(Offset.lerp(from, to, step / 10)!);
      await tester.pump(const Duration(milliseconds: 16));
    }
    await gesture.up();
    await pumpFor(tester);
    await pressCopy();
    expect(copied, ['Hi @Omar Khalil, the new plan is on example.com/plan']);

    // 2. Right-click, Copy: the whole message, as sent.
    copied.clear();
    await tester.tapAt(
      tester.getCenter(body(selectable)),
      buttons: kSecondaryMouseButton,
      kind: PointerDeviceKind.mouse,
    );
    await pumpFor(tester);
    await tester.tap(find.text('Copy'));
    await pumpFor(tester);
    expect(copied, [_selectable]);

    // 3. A click, then Cmd+C: the whole message.
    copied.clear();
    final other = history[2];
    await tester.tapAt(
      tester.getCenter(body(other.pk)),
      kind: PointerDeviceKind.mouse,
    );
    await pumpFor(tester);
    await pressCopy();
    expect(copied, [other.body]);
    messenger.setMockMethodCallHandler(SystemChannels.platform, null);
    debugPrint('AC5 (R11): drag, right-click Copy and Cmd+C all passed');

    // The screenshots.
    final providers = container(tester);
    final shots = <String, String>{};
    for (final language in [AppLanguage.en, AppLanguage.ar]) {
      for (final mode in [ThemeMode.light, ThemeMode.dark]) {
        providers.read(localeProvider.notifier).set(language);
        providers.read(themeModeProvider.notifier).set(mode);
        await pumpFor(tester);
        shots['m3-11-bubbles-${mode.name}-${language.name}'] = await _capture(
          tester,
        );
      }
    }
    binding.reportData = {'screenshots': shots};
  });
}
