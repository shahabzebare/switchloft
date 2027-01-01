// The thread's text bubble (spec M3-10, design notes): the P0-10 spike's
// bubble on a MessageDto, with the spike's tests of direction, formatting,
// links and sides.
import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

Widget _host(Widget child, {TextDirection direction = TextDirection.ltr}) =>
    MaterialApp(
      theme: switchloftTheme(Brightness.light),
      localizationsDelegates: appLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      home: Directionality(
        textDirection: direction,
        child: Scaffold(body: Center(child: child)),
      ),
    );

RichText _body(WidgetTester tester, int pk) => tester.widget<RichText>(
  find.descendant(
    of: find.byKey(ValueKey('body-$pk')),
    matching: find.byType(RichText),
  ),
);

List<TapGestureRecognizer> _links(WidgetTester tester, int pk) {
  final found = <TapGestureRecognizer>[];
  _body(tester, pk).text.visitChildren((span) {
    if (span is TextSpan && span.recognizer is TapGestureRecognizer) {
      found.add(span.recognizer! as TapGestureRecognizer);
    }
    return true;
  });
  return found;
}

void main() {
  group('text direction, from the first strong letter', () {
    testWidgets('an Arabic bubble is RTL in an LTR app', (tester) async {
      await tester.pumpWidget(
        _host(
          TextBubble(
            message: fakeMessage(pk: 1, body: 'مرحبا *بالعالم* hello'),
            maxWidth: 400,
          ),
        ),
      );
      expect(_body(tester, 1).textDirection, TextDirection.rtl);
    });

    testWidgets('an English bubble is LTR in an RTL app', (tester) async {
      await tester.pumpWidget(
        _host(
          TextBubble(
            message: fakeMessage(pk: 1, body: 'Hello _world_ مرحبا'),
            maxWidth: 400,
          ),
          direction: TextDirection.rtl,
        ),
      );
      expect(_body(tester, 1).textDirection, TextDirection.ltr);
    });

    testWidgets('a bubble with no strong letter follows the app', (
      tester,
    ) async {
      await tester.pumpWidget(
        _host(
          TextBubble(
            message: fakeMessage(pk: 1, body: '12:30 :)'),
            maxWidth: 400,
          ),
          direction: TextDirection.rtl,
        ),
      );
      expect(_body(tester, 1).textDirection, TextDirection.rtl);
    });

    testWidgets('a sender that is a number reads left to right in an RTL '
        'app, and an Arabic name right to left', (tester) async {
      await tester.pumpWidget(
        _host(
          Column(
            children: [
              TextBubble(message: fakeMessage(pk: 1), maxWidth: 400),
              TextBubble(
                message: fakeMessage(pk: 2, senderName: 'ليلى'),
                maxWidth: 400,
              ),
            ],
          ),
          direction: TextDirection.rtl,
        ),
      );
      expect(
        tester.widget<Text>(find.text('+15550000001')).textDirection,
        TextDirection.ltr,
      );
      expect(
        tester.widget<Text>(find.text('ليلى')).textDirection,
        TextDirection.rtl,
      );
    });
  });

  group('formatting and links', () {
    testWidgets('the body is parsed: markers become styles', (tester) async {
      await tester.pumpWidget(
        _host(
          TextBubble(
            message: fakeMessage(pk: 1, body: 'Hello *world* ~old~'),
            maxWidth: 400,
          ),
        ),
      );
      final text = _body(tester, 1).text;
      expect(text.toPlainText(), 'Hello world old');
      final styles = <TextStyle>[];
      void walk(InlineSpan span) {
        if (span.style case final style?) styles.add(style);
        if (span is TextSpan) span.children?.forEach(walk);
      }

      walk(text);
      expect(styles.any((s) => s.fontWeight == FontWeight.w700), isTrue);
      expect(
        styles.any((s) => s.decoration == TextDecoration.lineThrough),
        isTrue,
      );
    });

    testWidgets('tapping a link opens it with the launcher', (tester) async {
      final opened = <Uri>[];
      await tester.pumpWidget(
        _host(
          TextBubble(
            message: fakeMessage(pk: 1, body: 'see www.example.com/a now'),
            maxWidth: 400,
            launchLink: (uri) async {
              opened.add(uri);
              return true;
            },
          ),
        ),
      );
      final links = _links(tester, 1);
      expect(links, hasLength(1));
      links.single.onTap!();
      expect(opened, [Uri.parse('https://www.example.com/a')]);
    });

    testWidgets('link recognizers are disposed when the bubble changes or '
        'goes away', (tester) async {
      Widget bubble(String text) => _host(
        TextBubble(message: fakeMessage(pk: 1, body: text), maxWidth: 400),
      );
      expect(LinkTapRecognizer.debugLiveCount, 0);
      await tester.pumpWidget(bubble('https://a.example and www.b.example'));
      expect(LinkTapRecognizer.debugLiveCount, 2);
      await tester.pumpWidget(bubble('only https://c.example'));
      expect(LinkTapRecognizer.debugLiveCount, 1);
      await tester.pumpWidget(_host(const SizedBox()));
      expect(LinkTapRecognizer.debugLiveCount, 0);
    });
  });

  for (final direction in TextDirection.values) {
    final rtl = direction == TextDirection.rtl;
    testWidgets('own bubbles sit at the end and others at the start, with '
        'the time at the end, in ${direction.name}', (tester) async {
      tester.view.physicalSize = const Size(800, 600);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        _host(
          Column(
            children: [
              TextBubble(
                message: fakeMessage(pk: 1, body: 'صباح الخير'),
                maxWidth: 400,
              ),
              TextBubble(
                message: fakeMessage(pk: 2, body: 'Good morning', fromMe: true),
                maxWidth: 400,
              ),
            ],
          ),
          direction: direction,
        ),
      );
      final received = tester.getRect(find.byKey(const ValueKey('body-1')));
      final sent = tester.getRect(find.byKey(const ValueKey('body-2')));
      // The start side is the left in LTR and the right in RTL.
      expect(received.center.dx < 400, !rtl);
      expect(sent.center.dx > 400, !rtl);
      final time = tester.getRect(find.byKey(const ValueKey('time-2')));
      expect(rtl ? time.left < sent.right : time.right > sent.left, isTrue);
    });
  }

  testWidgets('own messages show the two ticks once delivered, and none '
      'before (until #74 draws every tick)', (tester) async {
    await tester.pumpWidget(
      _host(
        Column(
          children: [
            for (final (pk, ack) in [
              (1, AckDto.pending),
              (2, AckDto.server),
              (3, AckDto.device),
              (4, AckDto.read),
              (5, AckDto.error),
            ])
              TextBubble(
                message: fakeMessage(pk: pk, fromMe: true, ack: ack),
                maxWidth: 400,
              ),
            TextBubble(message: fakeMessage(pk: 6), maxWidth: 400),
          ],
        ),
      ),
    );
    for (final (pk, shown) in [
      (1, false),
      (2, false),
      (3, true),
      (4, true),
      (5, false),
      (6, false),
    ]) {
      expect(
        find.byKey(ValueKey('ticks-$pk')),
        shown ? findsOneWidget : findsNothing,
        reason: 'message $pk',
      );
    }
  });

  testWidgets('a reply shows the quoted sender and text, and "Media" for '
      'quoted media without text', (tester) async {
    await tester.pumpWidget(
      _host(
        Column(
          children: [
            TextBubble(
              message: fakeMessage(
                pk: 1,
                body: 'Yes',
                quoted: const QuotedDto(
                  senderName: 'Sam',
                  body: 'Coming?',
                  kind: MessageKindDto.text,
                ),
              ),
              maxWidth: 400,
            ),
            TextBubble(
              message: fakeMessage(
                pk: 2,
                body: 'Nice',
                quoted: const QuotedDto(kind: MessageKindDto.image),
              ),
              maxWidth: 400,
            ),
          ],
        ),
      ),
    );
    expect(find.text('Sam'), findsOneWidget);
    expect(find.text('Coming?'), findsOneWidget);
    expect(find.text('Media'), findsOneWidget);
  });

  testWidgets('a received message shows its sender only when asked, as in '
      'a group', (tester) async {
    await tester.pumpWidget(
      _host(
        Column(
          children: [
            TextBubble(message: fakeMessage(pk: 1), maxWidth: 400),
            TextBubble(
              message: fakeMessage(pk: 2, senderName: 'Direct'),
              maxWidth: 400,
              showSender: false,
            ),
          ],
        ),
      ),
    );
    expect(find.text('+15550000001'), findsOneWidget);
    expect(find.text('Direct'), findsNothing);
  });
}
