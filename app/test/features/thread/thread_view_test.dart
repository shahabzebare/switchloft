// The thread view on a FakeCoreApi (spec M3-10): the reversed scroll view
// (R1), pages without a jump (R2), date separators (R3), jumps with their
// progress, highlight and notices (R4, R5), new messages and the
// scroll-to-bottom button (R6, AC3), patches that rebuild one bubble (R8)
// and the cap's re-anchor (R9).
import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/features/thread/format/parsed_text.dart';
import 'package:switchloft/features/thread/state/message_window.dart';
import 'package:switchloft/features/thread/state/thread_clock.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';
import 'package:switchloft/features/thread/ui/bubbles/system_line.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';
import 'package:switchloft/features/thread/ui/date_separator.dart';
import 'package:switchloft/features/thread/ui/jump_to_date.dart';
import 'package:switchloft/features/thread/ui/thread_view.dart';

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

final _en = lookupAppLocalizations(const Locale('en'));

/// The thread of [_chat] over [history], under a header with the jump to a
/// date, in a 600 × 800 window, once its first page has come.
Future<FakeCoreApi> _pump(
  WidgetTester tester,
  List<MessageDto> history, {
  int cap = kMessageWindowCap,
  DatePicker? pickDate,
}) async {
  tester.view.physicalSize = const Size(600, 800);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final core = FakeCoreApi(history: {_chat: history});
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        threadClockProvider.overrideWithValue(() => _now),
        threadWindowCapProvider.overrideWithValue(cap),
        if (pickDate != null)
          threadDatePickerProvider.overrideWithValue(pickDate),
      ],
      child: MaterialApp(
        theme: switchloftTheme(Brightness.light),
        localizationsDelegates: appLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: const Scaffold(
          body: Column(
            children: [
              Align(
                alignment: AlignmentDirectional.centerEnd,
                child: JumpToDate(chat: _chat),
              ),
              Expanded(child: ThreadView(chat: _chat)),
            ],
          ),
        ),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return core;
}

List<MessageDto> _history(int count) => fakeHistory(
  _chat,
  count: count,
  end: _now.subtract(const Duration(hours: 1)),
);

Finder _tile(int pk) => find.byKey(ValueKey<int>(pk));

ScrollPosition _position(WidgetTester tester) => tester
    .state<ScrollableState>(
      find.descendant(
        of: find.byKey(const ValueKey('thread-scroll')),
        matching: find.byType(Scrollable),
      ),
    )
    .position;

Rect _viewport(WidgetTester tester) =>
    tester.getRect(find.byKey(const ValueKey('thread-scroll')));

/// The pks of the messages that show, top to bottom.
List<int> _shown(WidgetTester tester) {
  final viewport = _viewport(tester);
  final shown = <(double, int)>[];
  for (final element in find.byType(TextBubble).evaluate()) {
    final pk = (element.widget as TextBubble).message.pk;
    final box = tester.getRect(find.byWidget(element.widget));
    if (box.bottom > viewport.top && box.top < viewport.bottom) {
      shown.add((box.top, pk));
    }
  }
  shown.sort((a, b) => a.$1.compareTo(b.$1));
  return [for (final (_, pk) in shown) pk];
}

ThreadController _controller(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(ThreadView)))
        .read(threadControllerProvider(_chat).notifier);

ThreadState _state(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(ThreadView)))
        .read(threadControllerProvider(_chat));

MsgRef _ref(MessageDto message) => MsgRef(
  serverId: _chat.serverId,
  session: _chat.session,
  msgId: message.msgId,
);

/// Adds [count] new messages to [core]'s history and tells the thread.
void _arrive(FakeCoreApi core, int count) {
  final history = core.history[_chat]!;
  final pks = <int>[];
  for (var i = 0; i < count; i++) {
    final last = history.last;
    final message = fakeMessage(
      pk: last.pk + 1,
      ts: last.ts + 30,
      body: 'new ${last.pk + 1}',
      chatId: _chat.chatId,
    );
    history.add(message);
    pks.add(message.pk);
  }
  core.push([fakeMessagesChanged(_chat, pks)]);
}

void main() {
  testWidgets('a reversed CustomScrollView with a centre, its messages keyed '
      'by pk, the newest at the bottom (R1)', (tester) async {
    final history = _history(120);
    await _pump(tester, history);
    final view = tester.widget<CustomScrollView>(
      find.byKey(const ValueKey('thread-scroll')),
    );
    expect(view.reverse, isTrue);
    expect(view.center, isNotNull);
    expect(_tile(120), findsOneWidget);
    final newest = tester.getRect(_tile(120));
    expect(newest.bottom, closeTo(_viewport(tester).bottom, 1));
    expect(_shown(tester).last, 120);
  });

  group('pages (R2)', () {
    testWidgets('scrolling up near the oldest loaded message asks for the '
        'page before, and it comes without moving what shows', (tester) async {
      final core = await _pump(tester, _history(300));
      expect(core.messagesCalls, hasLength(1));
      final hold = core.holdMessages = Completer<void>();
      final position = _position(tester);
      position.jumpTo(position.maxScrollExtent - 100);
      await tester.pump();
      await tester.pump();
      expect(core.messagesCalls, hasLength(2));
      expect(core.messagesCalls.last.dir, Direction.older);
      final pk = _shown(tester).first;
      final before = tester.getTopLeft(_tile(pk));
      core.holdMessages = null;
      hold.complete();
      await tester.pump();
      await tester.pump();
      expect(_state(tester).window.length, 100);
      expect(tester.getTopLeft(_tile(pk)), before);
    });

    testWidgets('after a jump, scrolling down near the newest loaded message '
        'asks for the page after, and it comes without moving what shows', (
      tester,
    ) async {
      final history = _history(300);
      final core = await _pump(tester, history);
      await _controller(tester).jumpToMessage(_ref(history[100]));
      await tester.pumpAndSettle();
      final hold = core.holdMessages = Completer<void>();
      final position = _position(tester);
      position.jumpTo(position.minScrollExtent + 100);
      await tester.pump();
      await tester.pump();
      expect(core.messagesCalls.last.dir, Direction.newer);
      final pk = _shown(tester).last;
      final before = tester.getTopLeft(_tile(pk));
      core.holdMessages = null;
      hold.complete();
      await tester.pump();
      await tester.pump();
      expect(tester.getTopLeft(_tile(pk)), before);
      expect(_state(tester).window.newest?.pk, greaterThan(126));
    });
  });

  testWidgets('a date separator between messages of different local days: '
      'Today, Yesterday, the weekday, then the date (R3)', (tester) async {
    int at(int day, int hour) =>
        DateTime(2026, 12, day, hour).millisecondsSinceEpoch ~/ 1000;
    await _pump(tester, [
      fakeMessage(pk: 1, ts: at(10, 9), chatId: _chat.chatId),
      fakeMessage(pk: 2, ts: at(22, 9), chatId: _chat.chatId),
      fakeMessage(pk: 3, ts: at(24, 9), chatId: _chat.chatId),
      fakeMessage(pk: 4, ts: at(24, 10), chatId: _chat.chatId),
      fakeMessage(pk: 5, ts: at(25, 9), chatId: _chat.chatId),
    ]);
    expect(find.byType(DateSeparator), findsNWidgets(4));
    for (final label in ['Today', 'Yesterday', 'Tuesday', 'Dec 10, 2026']) {
      expect(find.text(label), findsOneWidget, reason: label);
    }
    final today = tester.getRect(find.text('Today'));
    final yesterday = tester.getRect(find.text('Yesterday'));
    expect(yesterday.top, lessThan(tester.getRect(_tile(3)).top));
    expect(tester.getRect(_tile(4)).bottom, lessThan(today.top));
    expect(today.bottom, lessThan(tester.getRect(_tile(5)).top));
  });

  group('jumps (R4, R5)', () {
    testWidgets('a jump to a date shows its progress while it looks, then '
        'the target, highlighted for about 2 s', (tester) async {
      final history = _history(400);
      final target = history[150];
      final time = DateTime.fromMillisecondsSinceEpoch(target.ts * 1000);
      final day = DateTime(time.year, time.month, time.day);
      final first = history.firstWhere(
        (m) => m.ts >= day.millisecondsSinceEpoch ~/ 1000,
      );
      final core = await _pump(tester, history, pickDate: (_, _) async => day);
      final hold = core.holdMessageAtOrAfter = Completer<void>();
      await tester.tap(find.byKey(const ValueKey('jump-to-date')));
      await tester.pump();
      await tester.pump();
      expect(find.byKey(const ValueKey('jump-progress')), findsOneWidget);
      core.holdMessageAtOrAfter = null;
      hold.complete();
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(find.byKey(const ValueKey('jump-progress')), findsNothing);
      expect(_shown(tester), contains(first.pk));
      expect(find.byKey(ValueKey('highlight-${first.pk}')), findsOneWidget);
      await tester.pump(const Duration(milliseconds: 1900));
      expect(find.byKey(ValueKey('highlight-${first.pk}')), findsOneWidget);
      await tester.pump(const Duration(milliseconds: 200));
      await tester.pumpAndSettle();
      expect(find.byKey(ValueKey('highlight-${first.pk}')), findsNothing);
    });

    testWidgets('a date after the newest message says so, and stays', (
      tester,
    ) async {
      await _pump(
        tester,
        _history(100),
        pickDate: (_, _) async => DateTime(2027, 2, 1),
      );
      await tester.tap(find.byKey(const ValueKey('jump-to-date')));
      await tester.pumpAndSettle();
      expect(find.textContaining('No messages from'), findsOneWidget);
      expect(_shown(tester).last, 100);
    });

    testWidgets('a jump to a message that is not stored says so, and stays '
        '(R5)', (tester) async {
      final history = _history(100);
      await _pump(tester, history);
      await jumpAndTell(
        tester.element(find.byType(ThreadView)),
        _controller(tester).jumpToMessage(
          const MsgRef(serverId: 'server-1', session: 'default', msgId: 'x'),
        ),
      );
      await tester.pump();
      expect(find.text(_en.threadNotCached), findsOneWidget);
      expect(_shown(tester).last, 100);
    });

    testWidgets('a jump to a quoted message shows it, highlighted (R5)', (
      tester,
    ) async {
      final history = _history(300);
      await _pump(tester, history);
      final target = history[40];
      await jumpAndTell(
        tester.element(find.byType(ThreadView)),
        _controller(tester).jumpToMessage(_ref(target)),
      );
      await tester.pump();
      await tester.pump();
      expect(_shown(tester), contains(target.pk));
      expect(find.byKey(ValueKey('highlight-${target.pk}')), findsOneWidget);
      await tester.pumpAndSettle(const Duration(seconds: 3));
    });
  });

  group('new messages (R6)', () {
    testWidgets('at the bottom, a new message shows at the bottom', (
      tester,
    ) async {
      final core = await _pump(tester, _history(100));
      _arrive(core, 1);
      await tester.pump();
      await tester.pump();
      expect(_shown(tester).last, 101);
      final newest = tester.getRect(_tile(101));
      expect(newest.bottom, closeTo(_viewport(tester).bottom, 1));
      expect(find.byKey(const ValueKey('scroll-to-bottom')), findsNothing);
    });

    testWidgets('scrolled up, 5 new messages leave the first visible message '
        'where it is, and the button shows 5 (AC3)', (tester) async {
      final core = await _pump(tester, _history(100));
      final position = _position(tester);
      position.jumpTo(position.pixels + 600);
      await tester.pumpAndSettle();
      final pk = _shown(tester).first;
      final before = tester.getTopLeft(_tile(pk));
      _arrive(core, 5);
      await tester.pump();
      await tester.pump();
      expect(tester.getTopLeft(_tile(pk)), before);
      final button = find.byKey(const ValueKey('scroll-to-bottom'));
      expect(button, findsOneWidget);
      expect(
        find.descendant(of: button, matching: find.text('5')),
        findsOneWidget,
      );
      await tester.tap(button);
      await tester.pumpAndSettle();
      expect(_shown(tester).last, 105);
      expect(find.byKey(const ValueKey('scroll-to-bottom')), findsNothing);
    });

    testWidgets('after a jump, the button goes back to the newest page', (
      tester,
    ) async {
      final history = _history(300);
      await _pump(tester, history);
      await _controller(tester).jumpToMessage(_ref(history[20]));
      await tester.pumpAndSettle(const Duration(seconds: 3));
      await tester.tap(find.byKey(const ValueKey('scroll-to-bottom')));
      await tester.pumpAndSettle();
      expect(_shown(tester).last, 300);
    });
  });

  testWidgets('a changed message rebuilds only its bubble (R8)', (
    tester,
  ) async {
    final core = await _pump(tester, _history(100));
    final shown = _shown(tester);
    final pk = shown[shown.length ~/ 2];
    final history = core.history[_chat]!;
    final index = history.indexWhere((m) => m.pk == pk);
    // Only the text changes: the same side, ticks and quote keep the
    // bubble's height, so no other bubble comes into view.
    final old = history[index];
    history[index] = fakeMessage(
      pk: pk,
      ts: old.ts,
      body: 'edited text',
      chatId: _chat.chatId,
      fromMe: old.fromMe,
      ack: old.ack,
      quoted: old.quoted,
    );
    final builds = TextBubble.debugBuilds;
    core.push([
      fakeMessagesChanged(_chat, [pk]),
    ]);
    await tester.pump();
    await tester.pump();
    expect(find.text('edited text'), findsOneWidget);
    expect(TextBubble.debugBuilds - builds, 1);
  });

  /// Scrolls 100 px a frame toward older messages, or newer ones when
  /// [newer], holding still for the frame after the entries change, as the
  /// macOS runs do, until that end of the chat shows or [frames] pass.
  /// Returns how many frames it took, and the most messages held at a
  /// frame.
  Future<({int frames, int most})> scrollToEnd(
    WidgetTester tester, {
    bool newer = false,
    int frames = 3000,
  }) async {
    final container = ProviderScope.containerOf(
      tester.element(find.byType(ThreadView)),
    );
    var hold = false;
    final watch = container.listen(
      threadControllerProvider(_chat).select((s) => s.layout),
      (_, _) => hold = true,
    );
    addTearDown(watch.close);
    final position = _position(tester);
    var frame = 0;
    var most = 0;
    for (; frame < frames; frame++) {
      final window = _state(tester).window;
      if (window.length > most) most = window.length;
      final done = newer
          ? window.reachedNewest &&
                position.pixels <= position.minScrollExtent + 1
          : window.reachedOldest &&
                position.pixels >= position.maxScrollExtent - 1;
      if (done) break;
      if (!hold) {
        position.jumpTo(
          (position.pixels + (newer ? -100 : 100)).clamp(
            position.minScrollExtent,
            position.maxScrollExtent,
          ),
        );
      }
      hold = false;
      await tester.pump();
    }
    return (frames: frame, most: most);
  }

  testWidgets('paging older to the start past the cap, with frames that '
      'hold still, never loads a page that the cap drops again (review of '
      'the macOS runs)', (tester) async {
    final core = await _pump(tester, _history(2000), cap: 150);
    // As tall as the app's thread area in its window.
    tester.view.physicalSize = const Size(920, 744);
    await tester.pumpAndSettle();
    final run = await scrollToEnd(tester);
    expect(_state(tester).window.reachedOldest, isTrue, reason: 'stalled');
    expect(run.frames, lessThan(3000));
    expect(run.most, lessThanOrEqualTo(150), reason: 'never over the cap');
    // 2,000 messages are 40 pages of 50: a few more for the cursors.
    expect(core.messagesCalls.length, lessThan(50));
    expect(_state(tester).window.length, lessThanOrEqualTo(150));
  });

  testWidgets('paging newer to the newest past the cap after a jump, with '
      'frames that hold still, never loads a page that the cap drops again '
      '(review of the macOS runs)', (tester) async {
    final history = _history(2000);
    final core = await _pump(tester, history, cap: 150);
    tester.view.physicalSize = const Size(920, 744);
    await _controller(tester).jumpToMessage(_ref(history[100]));
    await tester.pumpAndSettle(const Duration(seconds: 3));
    final calls = core.messagesCalls.length;
    final run = await scrollToEnd(tester, newer: true);
    expect(_state(tester).window.reachedNewest, isTrue, reason: 'stalled');
    expect(run.frames, lessThan(3000));
    expect(run.most, lessThanOrEqualTo(150), reason: 'never over the cap');
    // 1,900 messages are 38 pages of 50: a few more for the cursors.
    expect(core.messagesCalls.length - calls, lessThan(50));
    expect(_state(tester).window.length, lessThanOrEqualTo(150));
  });

  testWidgets('an older page that comes while nothing scrolls makes room '
      'above at once: the scroll extent grows', (tester) async {
    final core = await _pump(tester, _history(300));
    final hold = core.holdMessages = Completer<void>();
    final position = _position(tester);
    position.jumpTo(position.maxScrollExtent - 100);
    await tester.pump();
    await tester.pump();
    final before = position.maxScrollExtent;
    core.holdMessages = null;
    hold.complete();
    await tester.pump();
    await tester.pump();
    expect(_state(tester).window.length, 100);
    expect(position.maxScrollExtent, greaterThan(before + 1000));
  });

  testWidgets('pages dropped on the centre side of the screen leave what '
      'shows where it is (R9)', (tester) async {
    final core = await _pump(tester, _history(1000), cap: 150);
    var reanchors = 0;
    for (var i = 0; i < 12 && reanchors < 2; i++) {
      final hold = core.holdMessages = Completer<void>();
      final position = _position(tester);
      position.jumpTo(position.maxScrollExtent - 50);
      await tester.pump();
      await tester.pump();
      final pk = _shown(tester).first;
      final before = tester.getTopLeft(_tile(pk));
      final version = _state(tester).anchorVersion;
      core.holdMessages = null;
      hold.complete();
      await tester.pump();
      await tester.pump();
      await tester.pump();
      if (_state(tester).anchorVersion > version) reanchors++;
      expect(tester.getTopLeft(_tile(pk)), before, reason: 'page $i');
      expect(_state(tester).window.length, lessThanOrEqualTo(150));
    }
    expect(reanchors, greaterThan(0));
  });

  group('bubbles in the thread (spec M3-11)', () {
    testWidgets('tapping a quote jumps to the quoted message and highlights '
        'it (R4)', (tester) async {
      final history = _history(300);
      final target = history[40];
      final last = history.last;
      history[history.length - 1] = fakeMessage(
        pk: last.pk,
        ts: last.ts,
        body: 'the answer',
        chatId: _chat.chatId,
        quoted: QuotedDto(
          msg: _ref(target),
          senderName: target.sender?.displayName,
          body: target.body,
          kind: MessageKindDto.text,
        ),
      );
      await _pump(tester, history);
      expect(_shown(tester), isNot(contains(target.pk)));
      await tester.tap(find.byKey(ValueKey('quote-${last.pk}')));
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(_shown(tester), contains(target.pk));
      expect(find.byKey(ValueKey('highlight-${target.pk}')), findsOneWidget);
      await tester.pumpAndSettle(const Duration(seconds: 3));
    });

    testWidgets('a system message is a line in the middle, not a bubble '
        '(R6)', (tester) async {
      final history = _history(50);
      final last = history.last;
      history[history.length - 1] = fakeMessage(
        pk: last.pk,
        ts: last.ts,
        body: '',
        chatId: _chat.chatId,
        kind: MessageKindDto.system,
        system: const SystemDto(
          action: 'leave',
          participants: [
            PersonDto(id: '15550000002@c.us', displayName: 'Sara'),
          ],
        ),
      );
      await _pump(tester, history);
      final line = find.text('\u2068Sara\u2069 left');
      expect(line, findsOneWidget);
      expect(find.byType(SystemLine), findsOneWidget);
      expect(
        tester.getCenter(line).dx,
        moreOrLessEquals(_viewport(tester).center.dx, epsilon: 1),
      );
      expect(
        find.ancestor(of: line, matching: find.byType(TextBubble)),
        findsNothing,
      );
    });

    testWidgets('scrolling away and back parses no text again', (tester) async {
      final start = ParsedTextCache.debugParses;
      await _pump(tester, _history(300));
      // The thread parses through its cache.
      expect(ParsedTextCache.debugParses - start, greaterThan(0));
      final position = _position(tester);
      position.jumpTo(position.pixels + 1500);
      await tester.pump();
      await tester.pump();
      final parses = ParsedTextCache.debugParses;
      position.jumpTo(0);
      await tester.pump();
      await tester.pump();
      position.jumpTo(1500);
      await tester.pump();
      await tester.pump();
      expect(ParsedTextCache.debugParses - parses, 0);
    });
  });
}
