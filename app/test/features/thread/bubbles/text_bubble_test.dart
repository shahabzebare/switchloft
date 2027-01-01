// The thread's text bubble (spec M3-10, design notes; spec M3-11): the
// P0-10 spike's tests of direction, formatting, links and sides, on the
// production bubble.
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

  testWidgets('an update that changes only the ticks keeps the text\'s '
      'span and its link recognizers (spec M3-11)', (tester) async {
    // Each bridge update is a new MessageDto with new lists, equal ones.
    MessageDto message(AckDto ack) => fakeMessage(
      pk: 1,
      fromMe: true,
      ack: ack,
      body: 'see https://example.com @15550000003',
      mentions: [const PersonDto(id: '15550000003@c.us', displayName: 'Omar')],
    );
    // One host: only the message changes, as in the thread.
    final shown = ValueNotifier(message(AckDto.device));
    addTearDown(shown.dispose);
    await tester.pumpWidget(
      _host(
        ValueListenableBuilder<MessageDto>(
          valueListenable: shown,
          builder: (_, m, _) => TextBubble(message: m, maxWidth: 400),
        ),
      ),
    );
    // Text.rich wraps the span anew each build: the recognizers show
    // whether the span itself was kept.
    final links = _links(tester, 1);
    expect(links, hasLength(1));
    final live = LinkTapRecognizer.debugLiveCount;
    shown.value = message(AckDto.read);
    await tester.pump();
    await tester.pump();
    expect(find.byIcon(Icons.done_all), findsOneWidget);
    expect(identical(_links(tester, 1).single, links.single), isTrue);
    expect(LinkTapRecognizer.debugLiveCount, live);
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

  // Every tick, by ack, is in bubble_states_test.dart (spec M3-11, R8).

  testWidgets('a reply shows the quoted sender and text, and the kind\'s '
      'name for quoted media without text (spec M3-11, R4)', (tester) async {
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
    expect(find.text('Photo'), findsOneWidget);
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
