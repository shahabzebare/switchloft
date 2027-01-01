// Spec M3-11, AC4 (R10): what a screen reader says of a bubble: its
// sender, a summary of its content, its time and its status.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

const _ts = 1767139200;

Widget _host(Widget child, {Locale? locale}) => MaterialApp(
  theme: switchloftTheme(Brightness.light),
  locale: locale,
  localizationsDelegates: appLocalizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  home: Scaffold(
    body: SingleChildScrollView(child: Column(children: [child])),
  ),
);

Future<void> _pump(WidgetTester tester, MessageDto message, {Locale? locale}) =>
    tester.pumpWidget(
      _host(TextBubble(message: message, maxWidth: 400), locale: locale),
    );

void main() {
  final time = bubbleTime(_ts);

  testWidgets('an incoming bubble says its sender, text, time, "Edited" and '
      'reactions, in one node', (tester) async {
    final semantics = tester.ensureSemantics();
    await _pump(
      tester,
      fakeMessage(
        pk: 1,
        ts: _ts,
        senderName: 'Sara',
        body: '*Hello* @15550000003, see example.com',
        mentions: const [
          PersonDto(id: '15550000003@c.us', displayName: 'Omar'),
        ],
        edited: true,
        reactions: const [
          ReactionDto(emoji: '👍', count: 2, mine: true, people: []),
        ],
      ),
    );
    expect(
      find.bySemanticsLabel(
        'Sara, Hello @Omar, see example.com, $time, Edited, '
        'Reactions: 👍 2',
      ),
      findsOneWidget,
    );
    // The bubble's parts don't speak again on their own.
    expect(find.bySemanticsLabel('Sara'), findsNothing);
    expect(find.bySemanticsLabel(time), findsNothing);
    semantics.dispose();
  });

  testWidgets('an outgoing bubble says "You", its text, time and status', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    await _pump(
      tester,
      fakeMessage(
        pk: 2,
        ts: _ts,
        fromMe: true,
        body: 'On my way',
        ack: AckDto.read,
      ),
    );
    expect(
      find.bySemanticsLabel('You, On my way, $time, Read'),
      findsOneWidget,
    );
    semantics.dispose();
  });

  for (final (ack, failed, status) in [
    (AckDto.pending, false, 'Sending'),
    (AckDto.server, false, 'Sent'),
    (AckDto.device, false, 'Delivered'),
    (AckDto.played, false, 'Played'),
    (AckDto.server, true, 'Not sent'),
  ]) {
    testWidgets('the status of ${ack.name}${failed ? ', failed' : ''}: '
        '"$status"', (tester) async {
      final semantics = tester.ensureSemantics();
      await _pump(
        tester,
        fakeMessage(
          pk: 3,
          ts: _ts,
          fromMe: true,
          body: 'ok',
          ack: ack,
          failed: failed,
        ),
      );
      expect(find.bySemanticsLabel('You, ok, $time, $status'), findsOneWidget);
      semantics.dispose();
    });
  }

  testWidgets('media says its kind before its caption, and a deleted '
      'message only that it was deleted', (tester) async {
    final semantics = tester.ensureSemantics();
    await tester.pumpWidget(
      _host(
        Column(
          children: [
            TextBubble(
              message: fakeMessage(
                pk: 4,
                ts: _ts,
                senderName: 'Sara',
                body: 'the plan',
                kind: MessageKindDto.image,
              ),
              maxWidth: 400,
            ),
            TextBubble(
              message: fakeMessage(
                pk: 5,
                ts: _ts,
                senderName: 'Sara',
                body: 'secret',
                revoked: true,
              ),
              maxWidth: 400,
            ),
          ],
        ),
      ),
    );
    expect(
      find.bySemanticsLabel('Sara, Photo, the plan, $time'),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel('Sara, This message was deleted, $time'),
      findsOneWidget,
    );
    semantics.dispose();
  });

  testWidgets('in Arabic, with the Arabic comma', (tester) async {
    final semantics = tester.ensureSemantics();
    await _pump(
      tester,
      fakeMessage(
        pk: 6,
        ts: _ts,
        fromMe: true,
        body: 'مرحبا',
        ack: AckDto.read,
      ),
      locale: const Locale('ar'),
    );
    expect(find.bySemanticsLabel('أنت، مرحبا، $time، قُرئت'), findsOneWidget);
    semantics.dispose();
  });
}
