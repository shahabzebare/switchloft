// Spec M3-11, R4 to R9: what each state of a message shows. The goldens
// (bubbles_golden_test.dart) show how it looks.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/features/thread/ui/bubbles/ack_ticks.dart';
import 'package:switchloft/features/thread/ui/bubbles/reaction_chips.dart';
import 'package:switchloft/features/thread/ui/bubbles/sender_name.dart';
import 'package:switchloft/features/thread/ui/bubbles/system_line.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

Widget _host(
  Widget child, {
  TextDirection direction = TextDirection.ltr,
  Brightness brightness = Brightness.light,
  Locale? locale,
}) => MaterialApp(
  theme: switchloftTheme(brightness),
  locale: locale,
  localizationsDelegates: appLocalizationsDelegates,
  supportedLocales: AppLocalizations.supportedLocales,
  home: Directionality(
    textDirection: direction,
    child: Scaffold(
      body: Center(child: SingleChildScrollView(child: child)),
    ),
  ),
);

Future<void> _pump(WidgetTester tester, Widget child, {Locale? locale}) =>
    tester.pumpWidget(_host(child, locale: locale));

TextBubble _bubble(MessageDto message, {ValueChanged<MsgRef>? onQuoteTap}) =>
    TextBubble(message: message, maxWidth: 400, onQuoteTap: onQuoteTap);

Color? _colorOf(WidgetTester tester, String text) =>
    tester.widget<Text>(find.text(text)).style?.color;

/// The bubble's box: the decorated box in the bubble's color.
Rect _bubbleRect(WidgetTester tester, int pk) => tester.getRect(
  find
      .ancestor(
        of: find.byKey(ValueKey('time-$pk')),
        matching: find.byType(DecoratedBox),
      )
      .first,
);

const _msg = MsgRef(
  serverId: 'server-1',
  session: 'default',
  msgId: 'false_15550000001@c.us_Q1',
);

void main() {
  const lightIn = SwitchloftBubbleColors.lightIn;
  const lightOut = SwitchloftBubbleColors.lightOut;

  group('quotes (R4)', () {
    testWidgets('a quote shows its sender in the mention color, its kind '
        'icon and its text', (tester) async {
      await _pump(
        tester,
        _bubble(
          fakeMessage(
            pk: 1,
            body: 'Yes',
            quoted: const QuotedDto(
              msg: _msg,
              senderName: 'Sam',
              body: 'the plan',
              kind: MessageKindDto.image,
            ),
          ),
        ),
      );
      expect(find.text('Sam'), findsOneWidget);
      expect(_colorOf(tester, 'Sam'), lightIn.mention);
      expect(find.text('the plan'), findsOneWidget);
      expect(_colorOf(tester, 'the plan'), lightIn.meta);
      expect(find.byIcon(Icons.photo_camera_outlined), findsOneWidget);
    });

    testWidgets('quoted media without text shows the name of its kind', (
      tester,
    ) async {
      await _pump(
        tester,
        _bubble(
          fakeMessage(
            pk: 1,
            quoted: const QuotedDto(kind: MessageKindDto.voice),
          ),
        ),
      );
      expect(find.text('Voice message'), findsOneWidget);
      expect(find.byIcon(Icons.mic_none), findsOneWidget);
    });

    testWidgets('tapping the quote of a stored message jumps to it', (
      tester,
    ) async {
      final tapped = <MsgRef>[];
      await _pump(
        tester,
        _bubble(
          fakeMessage(
            pk: 1,
            quoted: const QuotedDto(
              msg: _msg,
              senderName: 'Sam',
              body: 'Coming?',
              kind: MessageKindDto.text,
            ),
          ),
          onQuoteTap: tapped.add,
        ),
      );
      await tester.tap(find.byKey(const ValueKey('quote-1')));
      expect(tapped, [_msg]);
    });

    testWidgets('the quote of a message that isn\'t stored is no button', (
      tester,
    ) async {
      final tapped = <MsgRef>[];
      await _pump(
        tester,
        _bubble(
          fakeMessage(
            pk: 1,
            quoted: const QuotedDto(
              senderName: 'Sam',
              body: 'Coming?',
              kind: MessageKindDto.text,
            ),
          ),
          onQuoteTap: tapped.add,
        ),
      );
      await tester.tap(find.byKey(const ValueKey('quote-1')));
      expect(tapped, isEmpty);
    });
  });

  group('edited and deleted (R5)', () {
    testWidgets('an edited message shows "Edited" in the meta color, on the '
        'line of its time', (tester) async {
      await _pump(tester, _bubble(fakeMessage(pk: 1, edited: true)));
      expect(find.text('Edited'), findsOneWidget);
      expect(_colorOf(tester, 'Edited'), lightIn.meta);
      final edited = tester.getRect(find.text('Edited'));
      final time = tester.getRect(find.byKey(const ValueKey('time-1')));
      expect(edited.center.dy, moreOrLessEquals(time.center.dy, epsilon: 1));
      expect(edited.right, lessThanOrEqualTo(time.left));
    });

    for (final direction in TextDirection.values) {
      testWidgets('a short edited message keeps "Edited", its time and ticks '
          'inside the bubble (${direction.name})', (tester) async {
        await tester.pumpWidget(
          _host(
            Column(
              children: [
                _bubble(fakeMessage(pk: 1, body: 'ok', edited: true)),
                _bubble(
                  fakeMessage(
                    pk: 2,
                    body: 'k',
                    fromMe: true,
                    edited: true,
                    ack: AckDto.read,
                  ),
                ),
              ],
            ),
            direction: direction,
          ),
        );
        for (final pk in [1, 2]) {
          final bubble = _bubbleRect(tester, pk);
          for (final part in [
            find.descendant(
              of: find.byKey(ValueKey('meta-$pk')),
              matching: find.text('Edited'),
            ),
            find.byKey(ValueKey('time-$pk')),
          ]) {
            final rect = tester.getRect(part);
            expect(
              rect.left >= bubble.left && rect.right <= bubble.right,
              isTrue,
              reason: 'message $pk: $rect in $bubble',
            );
          }
        }
        // The text stays at the bubble's start.
        final body = tester.getRect(find.byKey(const ValueKey('body-1')));
        final bubble = _bubbleRect(tester, 1);
        final rtl = direction == TextDirection.rtl;
        expect(
          rtl ? bubble.right - body.right : body.left - bubble.left,
          lessThan(12),
        );
      });
    }

    testWidgets('a deleted message shows the placeholder, and no text, '
        'quote, reactions or "Edited"', (tester) async {
      await _pump(
        tester,
        _bubble(
          fakeMessage(
            pk: 1,
            body: 'secret',
            revoked: true,
            edited: true,
            quoted: const QuotedDto(
              senderName: 'Sam',
              body: 'Coming?',
              kind: MessageKindDto.text,
            ),
            reactions: const [
              ReactionDto(emoji: '👍', count: 1, mine: false, people: []),
            ],
          ),
        ),
      );
      expect(find.text('This message was deleted'), findsOneWidget);
      expect(_colorOf(tester, 'This message was deleted'), lightIn.meta);
      expect(find.textContaining('secret'), findsNothing);
      expect(find.text('Coming?'), findsNothing);
      expect(find.byType(ReactionChips), findsNothing);
      expect(find.text('Edited'), findsNothing);
    });

    testWidgets('an own deleted message says the account deleted it', (
      tester,
    ) async {
      await _pump(
        tester,
        _bubble(fakeMessage(pk: 1, fromMe: true, revoked: true)),
      );
      expect(find.text('You deleted this message'), findsOneWidget);
      expect(find.byType(AckTicks), findsNothing);
    });
  });

  group('system lines (R6)', () {
    const sara = PersonDto(id: '15550000002@c.us', displayName: 'Sara');
    const omar = PersonDto(id: '15550000003@c.us', displayName: 'Omar');

    MessageDto system(String? action, List<PersonDto> people) => fakeMessage(
      pk: 1,
      body: '',
      kind: MessageKindDto.system,
      system: action == null
          ? null
          : SystemDto(action: action, participants: people),
    );

    // Each name is a first-strong isolate: it reads in its own direction.
    String iso(String name) => '\u2068$name\u2069';

    for (final (action, people, line) in [
      ('join', [sara, omar], '${iso('Sara')}, ${iso('Omar')} joined'),
      ('leave', [sara], '${iso('Sara')} left'),
      ('promote', [sara], '${iso('Sara')} is now an admin'),
      (
        'promote',
        [sara, omar],
        '${iso('Sara')}, ${iso('Omar')} are now admins',
      ),
      ('demote', [omar], '${iso('Omar')} is no longer an admin'),
      ('subject', [sara], 'Chat update'),
      (null, <PersonDto>[], 'Chat update'),
    ]) {
      testWidgets('$action with ${people.length} names', (tester) async {
        await _pump(tester, SystemLine(message: system(action, people)));
        expect(find.text(line), findsOneWidget);
      });
    }

    testWidgets('in Arabic, with the Arabic comma', (tester) async {
      await _pump(
        tester,
        SystemLine(message: system('join', [sara, omar])),
        locale: const Locale('ar'),
      );
      expect(find.text('انضم ${iso('Sara')}، ${iso('Omar')}'), findsOneWidget);
    });

    testWidgets('a system line is centered, without a bubble', (tester) async {
      await _pump(tester, SystemLine(message: system('leave', [sara])));
      final line = tester.getCenter(find.text('${iso('Sara')} left'));
      expect(line.dx, moreOrLessEquals(400, epsilon: 1));
      expect(
        find.byWidgetPredicate(
          (w) =>
              w is DecoratedBox &&
              w.decoration is BoxDecoration &&
              {
                lightIn.bubble,
                lightOut.bubble,
              }.contains((w.decoration as BoxDecoration).color),
        ),
        findsNothing,
      );
    });
  });

  group('reactions (R7)', () {
    const sara = PersonDto(id: '15550000002@c.us', displayName: 'Sara');
    const omar = PersonDto(id: '15550000003@c.us', displayName: 'Omar');

    Future<void> pumpReactions(WidgetTester tester) => _pump(
      tester,
      _bubble(
        fakeMessage(
          pk: 1,
          reactions: const [
            ReactionDto(emoji: '👍', count: 2, mine: true, people: [sara]),
            ReactionDto(emoji: '😂', count: 1, mine: false, people: [omar]),
          ],
        ),
      ),
    );

    testWidgets('each emoji shows with its count, under the bubble', (
      tester,
    ) async {
      await pumpReactions(tester);
      expect(find.text('👍 2'), findsOneWidget);
      expect(find.text('😂 1'), findsOneWidget);
      final chip = tester.getRect(find.text('👍 2'));
      expect(chip.top, greaterThan(_bubbleRect(tester, 1).bottom - 8));
    });

    testWidgets('the account\'s own reaction is highlighted', (tester) async {
      await pumpReactions(tester);
      BoxDecoration decoration(String emoji) =>
          tester
                  .widget<DecoratedBox>(
                    find.byKey(ValueKey('reaction-1-$emoji')),
                  )
                  .decoration
              as BoxDecoration;
      const colors = SwitchloftColors.light;
      expect(decoration('👍').color, colors.accentSoft);
      expect(decoration('😂').color, colors.surface);
      expect((decoration('👍').border! as Border).top.color, colors.accent);
    });

    testWidgets('the tooltip lists who reacted, the account first as "You"', (
      tester,
    ) async {
      await pumpReactions(tester);
      final tooltips = tester
          .widgetList<Tooltip>(
            find.descendant(
              of: find.byType(ReactionChips),
              matching: find.byType(Tooltip),
            ),
          )
          .map((t) => t.message)
          .toList();
      expect(tooltips, ['You, Sara', 'Omar']);
    });
  });

  group('ticks (R8)', () {
    Future<void> pumpTicks(
      WidgetTester tester,
      AckDto? ack, {
      bool failed = false,
      MessageKindDto kind = MessageKindDto.text,
      bool fromMe = true,
    }) => _pump(
      tester,
      _bubble(
        fakeMessage(
          pk: 1,
          fromMe: fromMe,
          ack: ack,
          failed: failed,
          kind: kind,
        ),
      ),
    );

    List<(IconData, Color?)> icons(WidgetTester tester) => [
      for (final icon in tester.widgetList<Icon>(
        find.descendant(of: find.byType(AckTicks), matching: find.byType(Icon)),
      ))
        (icon.icon!, icon.color),
    ];

    for (final (name, ack, failed, kind, expected) in [
      (
        '-1: a red "!"',
        AckDto.error,
        false,
        MessageKindDto.text,
        [(Icons.error_outline, lightOut.tickError)],
      ),
      (
        'failed: a red "!"',
        AckDto.server,
        true,
        MessageKindDto.text,
        [(Icons.error_outline, lightOut.tickError)],
      ),
      (
        '0: a clock',
        AckDto.pending,
        false,
        MessageKindDto.text,
        [(Icons.schedule, lightOut.meta)],
      ),
      (
        '1: one grey tick',
        AckDto.server,
        false,
        MessageKindDto.text,
        [(Icons.done, lightOut.meta)],
      ),
      (
        '2: two grey ticks',
        AckDto.device,
        false,
        MessageKindDto.text,
        [(Icons.done_all, lightOut.meta)],
      ),
      (
        '3: two blue ticks',
        AckDto.read,
        false,
        MessageKindDto.text,
        [(Icons.done_all, lightOut.tickRead)],
      ),
      (
        '4 on text: two blue ticks',
        AckDto.played,
        false,
        MessageKindDto.text,
        [(Icons.done_all, lightOut.tickRead)],
      ),
      (
        '4 on a voice message: two blue ticks and played',
        AckDto.played,
        false,
        MessageKindDto.voice,
        [
          (Icons.done_all, lightOut.tickRead),
          (Icons.play_arrow_rounded, lightOut.tickRead),
        ],
      ),
      (
        '4 on a video: two blue ticks and played',
        AckDto.played,
        false,
        MessageKindDto.video,
        [
          (Icons.done_all, lightOut.tickRead),
          (Icons.play_arrow_rounded, lightOut.tickRead),
        ],
      ),
    ]) {
      testWidgets(name, (tester) async {
        await pumpTicks(tester, ack, failed: failed, kind: kind);
        expect(icons(tester), expected);
      });
    }

    testWidgets('a received message has no ticks', (tester) async {
      await pumpTicks(tester, null, fromMe: false);
      expect(find.byType(AckTicks), findsNothing);
    });
  });

  group('sender names in groups (R9)', () {
    testWidgets('a received bubble names its sender in the color of their '
        'id', (tester) async {
      await _pump(
        tester,
        Column(
          children: [
            _bubble(
              fakeMessage(
                pk: 1,
                senderId: '15550000002@c.us',
                senderName: 'Sara',
              ),
            ),
            _bubble(
              fakeMessage(
                pk: 2,
                senderId: '15550000002@c.us',
                senderName: 'Sara',
              ),
            ),
          ],
        ),
      );
      final color = senderNameColor('15550000002@c.us', Brightness.light);
      expect(SwitchloftBubbleColors.sendersLight, contains(color));
      final names = tester.widgetList<Text>(find.text('Sara'));
      expect(names.map((t) => t.style?.color), [color, color]);
    });

    test('the same id has the same color in both themes, at the same place '
        'in the palette', () {
      for (final id in ['15550000002@c.us', '123456789012345@lid']) {
        final light = SwitchloftBubbleColors.sendersLight.indexOf(
          senderNameColor(id, Brightness.light),
        );
        final dark = SwitchloftBubbleColors.sendersDark.indexOf(
          senderNameColor(id, Brightness.dark),
        );
        expect(light, isNonNegative);
        expect(light, dark);
        expect(senderNameColor(id, Brightness.light), isNotNull);
      }
    });

    test('people get different colors: 40 ids use every color', () {
      final used = {
        for (var n = 0; n < 40; n++)
          senderNameColor('1555000${1000 + n}@c.us', Brightness.light),
      };
      expect(used, SwitchloftBubbleColors.sendersLight.toSet());
    });
  });
}
