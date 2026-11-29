import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/spikes/thread/bubbles.dart';
import 'package:switchloft/src/rust/api/spike.dart';

import 'fake_thread_source.dart';

void main() {
  Widget host(Widget child, {TextDirection direction = TextDirection.ltr}) =>
      MaterialApp(
        home: Directionality(
          textDirection: direction,
          child: Scaffold(body: Center(child: child)),
        ),
      );

  RichText body(WidgetTester tester, int pk) => tester.widget<RichText>(
    find.descendant(
      of: find.byKey(ValueKey('body-$pk')),
      matching: find.byType(RichText),
    ),
  );

  List<TapGestureRecognizer> linkRecognizers(WidgetTester tester, int pk) {
    final found = <TapGestureRecognizer>[];
    body(tester, pk).text.visitChildren((span) {
      if (span is TextSpan && span.recognizer is TapGestureRecognizer) {
        found.add(span.recognizer! as TapGestureRecognizer);
      }
      return true;
    });
    return found;
  }

  SpikeMessageDto media(
    int pk,
    SpikeMessageKind kind, {
    int? width,
    int? height,
    int? durationMs,
    String body = '',
  }) => SpikeMessageDto(
    pk: pk,
    sender: '22222222201@c.us',
    fromMe: false,
    ts: 1735603200,
    body: body,
    kind: kind,
    reply: null,
    mediaPath: '/nonexistent/$pk',
    width: width,
    height: height,
    durationMs: durationMs,
  );

  group('text direction (R7, AC3)', () {
    testWidgets('an Arabic bubble is RTL in an LTR app', (tester) async {
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: textMessage(1, body: 'مرحبا *بالعالم* hello'),
            maxWidth: 400,
          ),
        ),
      );
      expect(body(tester, 1).textDirection, TextDirection.rtl);
    });

    testWidgets('an English bubble is LTR in an RTL app', (tester) async {
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: textMessage(1, body: 'Hello _world_ مرحبا'),
            maxWidth: 400,
          ),
          direction: TextDirection.rtl,
        ),
      );
      expect(body(tester, 1).textDirection, TextDirection.ltr);
    });

    testWidgets('a bubble with no strong letter follows the app', (
      tester,
    ) async {
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: textMessage(1, body: '12:30 :)'),
            maxWidth: 400,
          ),
          direction: TextDirection.rtl,
        ),
      );
      expect(body(tester, 1).textDirection, TextDirection.rtl);
    });
  });

  group('formatting and links (R6)', () {
    testWidgets('the body is parsed: markers become styles', (tester) async {
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: textMessage(1, body: 'Hello *world* ~old~'),
            maxWidth: 400,
          ),
        ),
      );
      final text = body(tester, 1).text;
      expect(text.toPlainText(), 'Hello world old');
      // visitChildren skips spans without text of their own, such as the
      // bold wrapper, so walk the whole tree.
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
        host(
          MessageBubble(
            message: textMessage(1, body: 'see www.example.com/a now'),
            maxWidth: 400,
            launchLink: (uri) async {
              opened.add(uri);
              return true;
            },
          ),
        ),
      );
      final links = linkRecognizers(tester, 1);
      expect(links, hasLength(1));
      links.single.onTap!();
      expect(opened, [Uri.parse('https://www.example.com/a')]);
    });

    testWidgets('link recognizers are disposed when the bubble changes or '
        'goes away (design note)', (tester) async {
      Widget bubble(String text) => host(
        MessageBubble(message: textMessage(1, body: text), maxWidth: 400),
      );
      expect(LinkTapRecognizer.debugLiveCount, 0);
      await tester.pumpWidget(bubble('https://a.example and www.b.example'));
      expect(LinkTapRecognizer.debugLiveCount, 2);
      await tester.pumpWidget(bubble('only https://c.example'));
      expect(LinkTapRecognizer.debugLiveCount, 1);
      await tester.pumpWidget(host(const SizedBox()));
      expect(LinkTapRecognizer.debugLiveCount, 0);
    });
  });

  group('images (R8)', () {
    Future<void> pumpImage(
      WidgetTester tester, {
      int? width,
      int? height,
      double maxWidth = 600,
    }) async {
      tester.view.devicePixelRatio = 2;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: media(
              1,
              SpikeMessageKind.image,
              width: width,
              height: height,
            ),
            maxWidth: maxWidth,
          ),
        ),
      );
    }

    Size imageSize(WidgetTester tester) =>
        tester.getSize(find.byKey(const ValueKey('image-1')));

    int? cacheWidth(WidgetTester tester) {
      final image = tester.widget<Image>(
        find.descendant(
          of: find.byKey(const ValueKey('image-1')),
          matching: find.byType(Image),
        ),
      );
      return (image.image as ResizeImage).width;
    }

    testWidgets('a landscape image is sized from the DTO before decoding', (
      tester,
    ) async {
      await pumpImage(tester, width: 1280, height: 720);
      expect(imageSize(tester), const Size(300, 168.75));
      expect(cacheWidth(tester), 600, reason: 'width × device pixel ratio');
    });

    testWidgets('a tall image is capped in height', (tester) async {
      await pumpImage(tester, width: 720, height: 1280);
      expect(imageSize(tester), const Size(202.5, 360));
      expect(cacheWidth(tester), 405);
    });

    testWidgets('a narrow window makes the image narrower', (tester) async {
      await pumpImage(tester, width: 1280, height: 720, maxWidth: 200);
      expect(imageSize(tester), const Size(200, 112.5));
      expect(cacheWidth(tester), 400);
    });

    testWidgets('an image without a size gets a 4:3 box', (tester) async {
      await pumpImage(tester);
      expect(imageSize(tester), const Size(300, 225));
    });
  });

  group('voice (R9)', () {
    testWidgets('a voice note is a fixed-height placeholder with its length', (
      tester,
    ) async {
      await tester.pumpWidget(
        host(
          Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              MessageBubble(
                message: media(1, SpikeMessageKind.voice, durationMs: 5000),
                maxWidth: 400,
              ),
              MessageBubble(
                message: media(2, SpikeMessageKind.voice, durationMs: 150000),
                maxWidth: 400,
              ),
              MessageBubble(
                message: media(3, SpikeMessageKind.voice),
                maxWidth: 400,
              ),
            ],
          ),
        ),
      );
      expect(find.text('0:05'), findsOneWidget);
      expect(find.text('2:30'), findsOneWidget);
      expect(find.text('-:--'), findsOneWidget);
      expect(find.byIcon(Icons.play_arrow_rounded), findsNWidgets(3));
      for (final pk in [1, 2, 3]) {
        expect(tester.getSize(find.byKey(ValueKey('voice-$pk'))).height, 48);
        expect(find.byKey(ValueKey('waveform-$pk')), findsOneWidget);
      }
    });
  });

  testWidgets('a reply shows the quoted sender and text', (tester) async {
    final reply = const SpikeMessageDto(
      pk: 1,
      sender: '22222222201@c.us',
      fromMe: false,
      ts: 1735603200,
      body: 'yes',
      kind: SpikeMessageKind.text,
      reply: SpikeReplyDto(
        pk: null,
        sender: '22222222202@c.us',
        body: 'Coming?',
        hasMedia: false,
      ),
      mediaPath: null,
      width: null,
      height: null,
      durationMs: null,
    );
    await tester.pumpWidget(host(MessageBubble(message: reply, maxWidth: 400)));
    expect(find.text('Coming?'), findsOneWidget);
    expect(find.text('+22222222202'), findsOneWidget);
  });

  testWidgets('phone numbers read left to right in an RTL app', (tester) async {
    final reply = const SpikeMessageDto(
      pk: 1,
      sender: '447700900123@c.us',
      fromMe: false,
      ts: 1735603200,
      body: 'نعم',
      kind: SpikeMessageKind.text,
      reply: SpikeReplyDto(
        pk: null,
        sender: '966500000002@c.us',
        body: 'Coming?',
        hasMedia: false,
      ),
      mediaPath: null,
      width: null,
      height: null,
      durationMs: null,
    );
    await tester.pumpWidget(
      host(
        MessageBubble(message: reply, maxWidth: 400),
        direction: TextDirection.rtl,
      ),
    );
    for (final number in ['+447700900123', '+966500000002']) {
      final text = tester.widget<Text>(find.text(number));
      expect(text.textDirection, TextDirection.ltr, reason: number);
    }
  });

  testWidgets('own messages sit at the end, others at the start', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      host(
        SizedBox(
          width: 800,
          child: Column(
            children: [
              MessageBubble(
                message: textMessage(1, body: 'theirs', fromMe: false),
                maxWidth: 400,
              ),
              MessageBubble(
                message: textMessage(2, body: 'mine', fromMe: true),
                maxWidth: 400,
              ),
            ],
          ),
        ),
      ),
    );
    final theirs = tester.getRect(find.byKey(const ValueKey('body-1')));
    final mine = tester.getRect(find.byKey(const ValueKey('body-2')));
    expect(theirs.center.dx, lessThan(400));
    expect(mine.center.dx, greaterThan(400));
  });

  group('jump-to (P0-11)', () {
    SpikeMessageDto replyTo(int? quotedPk) => SpikeMessageDto(
      pk: 7,
      sender: '22222222201@c.us',
      fromMe: false,
      ts: 1735603200,
      body: 'yes',
      kind: SpikeMessageKind.text,
      reply: SpikeReplyDto(
        pk: quotedPk,
        sender: '22222222202@c.us',
        body: 'Coming?',
        hasMedia: false,
      ),
      mediaPath: null,
      width: null,
      height: null,
      durationMs: null,
    );

    testWidgets('a quote of a known message can be tapped (R5)', (
      tester,
    ) async {
      final tapped = <int>[];
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: replyTo(3),
            maxWidth: 400,
            onQuoteTap: tapped.add,
          ),
        ),
      );
      await tester.tap(find.byKey(const ValueKey('quote-7')));
      expect(tapped, [3]);
    });

    testWidgets('a quote of an unknown message is not a button', (
      tester,
    ) async {
      await tester.pumpWidget(
        host(
          MessageBubble(
            message: replyTo(null),
            maxWidth: 400,
            onQuoteTap: (_) => fail('not tappable'),
          ),
        ),
      );
      expect(find.text('Coming?'), findsOneWidget);
      expect(find.byKey(const ValueKey('quote-7')), findsNothing);
      await tester.tap(find.text('Coming?')); // onQuoteTap would fail
    });

    testWidgets('the highlight paints the row while it lasts (R6)', (
      tester,
    ) async {
      final highlight = ValueNotifier<double>(1);
      Color color() => tester
          .widget<ColoredBox>(find.byKey(const ValueKey('highlight-7')))
          .color;
      await tester.pumpWidget(
        host(
          SizedBox(
            width: 800, // as wide as the thread
            child: MessageBubble(
              message: replyTo(3),
              maxWidth: 400,
              highlight: highlight,
            ),
          ),
        ),
      );
      expect(color().a, greaterThan(0));
      final full = tester.getSize(find.byKey(const ValueKey('highlight-7')));
      expect(full.width, 800, reason: 'the whole row');
      highlight.value = 0;
      await tester.pump();
      expect(color().a, 0);
    });
  });
}
