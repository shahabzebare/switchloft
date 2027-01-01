// The global search panel on a FakeCoreApi (spec M3-21): it opens from the
// inbox's search field and Ctrl/Cmd+Shift+F (R5), says that only stored
// messages are searched (R7), searches 250 ms after typing stops (R8),
// groups the hits by chat, newest first (R5), filters by session, sender
// and dates (R5), and opens a hit's chat at its message (R5).
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/inbox/state/inbox_clock.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/features/inbox/ui/search_panel.dart';
import 'package:switchloft/features/search/data/search_repository.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';

final _en = lookupAppLocalizations(const Locale('en'));

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

int _ts(DateTime time) => time.millisecondsSinceEpoch ~/ 1000;

const _layla = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

const _team = ChatRef(
  serverId: 'server-1',
  session: 'home',
  chatId: '120363000000000001@g.us',
);

/// The chats' histories: 60 messages each, the hits among them.
final _history = {
  _layla: fakeHistory(_layla, count: 60, end: _now),
  _team: fakeHistory(_team, count: 60, end: _now),
};

/// A hit on message [index] of [chat]'s history.
SearchHitDto _hit(
  ChatRef chat,
  int index, {
  String text = 'lunch at the café',
  String highlight = 'lunch',
  String? sender,
}) {
  final message = _history[chat]![index];
  return SearchHitDto(
    msg: MsgRef(
      serverId: chat.serverId,
      session: chat.session,
      msgId: message.msgId,
    ),
    chat: chat,
    chatName: chat == _layla ? 'Layla' : 'Team',
    sessionName: chat.session,
    sessionColor: chat == _layla ? 0 : 2,
    senderName: sender ?? (chat == _layla ? 'Layla' : 'Omar'),
    ts: message.ts,
    snippet: SnippetDto(
      text: text,
      highlights: [
        HighlightDto(
          start: text.indexOf(highlight),
          end: text.indexOf(highlight) + highlight.length,
        ),
      ],
    ),
  );
}

FakeCoreApi _core({List<SearchHitDto>? hits}) => FakeCoreApi(
  chats: [
    fakeChat(pk: 1, chatId: _layla.chatId, displayName: 'Layla'),
    fakeChat(
      pk: 2,
      chatId: _team.chatId,
      session: 'home',
      kind: ChatKindDto.group,
      displayName: 'Team',
      sessionColor: 2,
    ),
  ],
  sessions: [
    fakeSession(),
    fakeSession(name: 'home', color: 2),
  ],
  history: _history,
  searchHits:
      hits ??
      [
        _hit(_layla, 50, sender: 'Layla'),
        _hit(_team, 45),
        _hit(_layla, 30),
        _hit(_team, 10, text: 'no lunch today'),
      ],
);

/// The Inbox screen on [core].
Future<void> _pump(
  WidgetTester tester,
  FakeCoreApi core, {
  DateRangePicker? pickRange,
  int pageSize = kSearchPageSize,
}) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        inboxClockProvider.overrideWithValue(() => _now),
        searchPageSizeProvider.overrideWithValue(pageSize),
        if (pickRange != null)
          searchDateRangePickerProvider.overrideWithValue(pickRange),
      ],
      child: MaterialApp(
        theme: switchloftTheme(Brightness.light),
        localizationsDelegates: appLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: const Scaffold(body: InboxPage()),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

/// Opens the panel from the search field at the top of the list.
Future<void> _open(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('inbox-search-field')));
  await tester.pumpAndSettle();
}

/// Types [text] into the panel's field, then waits out the debounce.
Future<void> _search(WidgetTester tester, String text) async {
  await tester.enterText(find.byKey(const ValueKey('search-field')), text);
  await tester.pump(kSearchDebounce);
  await tester.pumpAndSettle();
}

Finder get _panel => find.byKey(const ValueKey('search-panel'));
Finder get _list => find.byKey(const ValueKey('inbox-list'));

/// The keys of the result rows, top to bottom: `chat:<chatId>` for a
/// chat's heading, `hit:<msgId>` for a hit.
List<String> _rows(WidgetTester tester) {
  final rows = find.byWidgetPredicate((widget) {
    final key = widget.key;
    return key is ValueKey<String> &&
        (key.value.startsWith('chat:') || key.value.startsWith('hit:'));
  });
  final found = [
    for (final element in rows.evaluate())
      (
        (element.widget.key! as ValueKey<String>).value,
        tester.getTopLeft(find.byWidget(element.widget)).dy,
      ),
  ]..sort((a, b) => a.$2.compareTo(b.$2));
  return [for (final (key, _) in found) key];
}

/// The key of [chat]'s heading in the results.
String _chatKey(ChatRef chat) =>
    'chat:${chat.serverId}/${chat.session}/${chat.chatId}';

/// The key of the hit on message [index] of [chat].
String _hitKey(ChatRef chat, int index) =>
    'hit:${chat.serverId}/${chat.session}/${_history[chat]![index].msgId}';

InboxState _inbox(WidgetTester tester) =>
    tester.container().read(inboxControllerProvider);

void main() {
  group('opening and closing (R5, R7)', () {
    testWidgets('the search field at the top of the chat list opens the '
        'panel in its place, with the line that only stored messages are '
        'searched; the close button and Escape bring the list back', (
      tester,
    ) async {
      await _pump(tester, _core());
      expect(find.byKey(const ValueKey('inbox-search-field')), findsOneWidget);
      expect(_list, findsOneWidget);
      expect(_panel, findsNothing);

      await _open(tester);
      expect(_panel, findsOneWidget);
      expect(_list, findsNothing, reason: "in the list's place");
      expect(find.text(_en.searchLocalOnly), findsOneWidget);
      final field = tester.widget<EditableText>(
        find.descendant(
          of: find.byKey(const ValueKey('search-field')),
          matching: find.byType(EditableText),
        ),
      );
      expect(field.focusNode.hasFocus, isTrue, reason: 'ready to type');

      await tester.tap(find.byTooltip(_en.searchClose));
      await tester.pumpAndSettle();
      expect(_panel, findsNothing);
      expect(_list, findsOneWidget);

      await _open(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(_panel, findsNothing);
      expect(_list, findsOneWidget);
    });

    for (final platform in [TargetPlatform.linux, TargetPlatform.macOS]) {
      testWidgets('${platform == TargetPlatform.macOS ? 'Cmd' : 'Ctrl'}'
          '+Shift+F opens the panel on ${platform.name}', (tester) async {
        debugDefaultTargetPlatformOverride = platform;
        try {
          await _pump(tester, _core());
          final modifier = platform == TargetPlatform.macOS
              ? LogicalKeyboardKey.metaLeft
              : LogicalKeyboardKey.controlLeft;
          await tester.sendKeyDownEvent(modifier);
          await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
          await tester.sendKeyEvent(LogicalKeyboardKey.keyF);
          await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
          await tester.sendKeyUpEvent(modifier);
          await tester.pumpAndSettle();
          expect(_panel, findsOneWidget);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  });

  group('searching (R5, R8)', () {
    testWidgets('typing searches 250 ms after the last key, once, in every '
        'session', (tester) async {
      final core = _core();
      await _pump(tester, core);
      await _open(tester);
      final field = find.byKey(const ValueKey('search-field'));
      await tester.enterText(field, 'lu');
      await tester.pump(const Duration(milliseconds: 200));
      await tester.enterText(field, 'lunch');
      await tester.pump(const Duration(milliseconds: 200));
      expect(core.searchCalls, isEmpty, reason: 'typing goes on');
      await tester.pump(const Duration(milliseconds: 50));
      await tester.pumpAndSettle();
      expect(core.searchCalls, hasLength(1));
      final query = core.searchCalls.single;
      expect(query.text, 'lunch');
      expect(query.sessions, isEmpty);
      expect(query.chat, isNull);
      expect(query.cursor, isNull);
      expect(query.limit, kSearchPageSize);
    });

    testWidgets('the hits are grouped by chat, the chat with the newest hit '
        'first, each chat\'s hits newest first', (tester) async {
      await _pump(tester, _core());
      await _open(tester);
      await _search(tester, 'lunch');
      expect(_rows(tester), [
        _chatKey(_layla),
        _hitKey(_layla, 50),
        _hitKey(_layla, 30),
        _chatKey(_team),
        _hitKey(_team, 45),
        _hitKey(_team, 10),
      ]);
      expect(find.text('Layla'), findsWidgets);
      expect(find.text('Team'), findsOneWidget);
    });

    testWidgets('the same group in two sessions is two groups, each hit '
        'once', (tester) async {
      const twin = ChatRef(
        serverId: 'server-1',
        session: 'default',
        chatId: '120363000000000001@g.us',
      );
      final teamHit = _hit(_team, 45);
      final twinHit = SearchHitDto(
        msg: MsgRef(
          serverId: twin.serverId,
          session: twin.session,
          msgId: teamHit.msg.msgId,
        ),
        chat: twin,
        chatName: 'Team',
        sessionName: twin.session,
        sessionColor: 0,
        senderName: 'Omar',
        ts: teamHit.ts - 60,
        snippet: teamHit.snippet,
      );
      await _pump(tester, _core(hits: [teamHit, twinHit]));
      await _open(tester);
      await _search(tester, 'lunch');
      expect(tester.takeException(), isNull);
      expect(_rows(tester), [
        _chatKey(_team),
        _hitKey(_team, 45),
        _chatKey(twin),
        'hit:${twin.serverId}/${twin.session}/${teamHit.msg.msgId}',
      ]);
    });

    testWidgets('a hit shows its sender, its time and its snippet, with the '
        'matched words highlighted (R4)', (tester) async {
      await _pump(
        tester,
        _core(
          hits: [_hit(_team, 45, text: 'lunch at one?', highlight: 'lunch')],
        ),
      );
      await _open(tester);
      await _search(tester, 'lunch');
      final row = find.byKey(ValueKey(_hitKey(_team, 45)));
      expect(
        find.descendant(of: row, matching: find.text('Omar')),
        findsOneWidget,
      );
      final snippet = tester.widget<RichText>(
        find.descendant(
          of: find.descendant(
            of: row,
            matching: find.byKey(const ValueKey('search-snippet')),
          ),
          matching: find.byType(RichText),
        ),
      );
      final spans = <TextSpan>[];
      snippet.text.visitChildren((span) {
        if (span is TextSpan && span.text != null) spans.add(span);
        return true;
      });
      expect(spans.map((span) => span.text), ['lunch', ' at one?']);
      expect(spans.first.style?.fontWeight, FontWeight.w700);
      expect(spans.last.style?.fontWeight, isNot(FontWeight.w700));
    });

    testWidgets('nothing found says so', (tester) async {
      await _pump(tester, _core());
      await _open(tester);
      await _search(tester, 'nothing');
      expect(find.text(_en.searchNoResults), findsOneWidget);
    });

    testWidgets('more hits page in by the cursor as the list ends', (
      tester,
    ) async {
      final hits = [for (var i = 0; i < 7; i++) _hit(_layla, 50 - i)];
      final core = _core(hits: hits);
      await _pump(tester, core, pageSize: 3);
      await _open(tester);
      await _search(tester, 'lunch');
      await tester.pumpAndSettle();
      // The list is short: each page asks for the next as it shows its end.
      expect(core.searchCalls.length, 3);
      expect(core.searchCalls[1].cursor, isNotNull);
      expect(
        _rows(tester).where((row) => row.startsWith('hit:')),
        hasLength(7),
      );
    });
  });

  group('filters (R5)', () {
    testWidgets('a session chip, the sender and a range of days narrow the '
        'search', (tester) async {
      final core = _core();
      await _pump(
        tester,
        core,
        pickRange: (_, _) async => DateTimeRange(
          start: DateTime(2026, 12, 1),
          end: DateTime(2026, 12, 24),
        ),
      );
      await _open(tester);
      await _search(tester, 'lunch');
      await tester.tap(
        find.byKey(const ValueKey('search-session-server-1/home')),
      );
      await tester.pump(kSearchDebounce);
      await tester.pumpAndSettle();
      expect(core.searchCalls.last.sessions, [
        const SessionRef(serverId: 'server-1', name: 'home'),
      ]);
      expect(
        _rows(tester).where((row) => row.startsWith('hit:')),
        hasLength(2),
      );

      await tester.enterText(
        find.byKey(const ValueKey('search-sender')),
        'omar',
      );
      await tester.pump(kSearchDebounce);
      await tester.pumpAndSettle();
      expect(core.searchCalls.last.sender, 'omar');

      await tester.tap(find.byKey(const ValueKey('search-dates')));
      await tester.pump(kSearchDebounce);
      await tester.pumpAndSettle();
      expect(core.searchCalls.last.fromTs, _ts(DateTime(2026, 12, 1)));
      expect(
        core.searchCalls.last.toTs,
        _ts(DateTime(2026, 12, 25)) - 1,
        reason: 'to the end of the last day',
      );
      expect(core.searchCalls.last.text, 'lunch');
      expect(core.searchCalls.last.sessions, hasLength(1));
      expect(find.byTooltip(_en.searchClearDates), findsOneWidget);

      await tester.tap(find.byTooltip(_en.searchClearDates));
      await tester.pump(kSearchDebounce);
      await tester.pumpAndSettle();
      expect(core.searchCalls.last.fromTs, isNull);
      expect(core.searchCalls.last.toTs, isNull);
    });

    // A day the clocks change is 23 or 25 hours long where they do (Europe:
    // 29 March and 25 October 2026): the range still runs to the end of its
    // last day, not 24 hours after its start. Only a time zone with daylight
    // saving tells the two apart (`TZ=Europe/Berlin flutter test …`).
    for (final last in [DateTime(2026, 3, 29), DateTime(2026, 10, 25)]) {
      testWidgets('a range ending ${last.month}/${last.day}, a day the clocks '
          'may change, runs to the end of that day', (tester) async {
        final core = _core();
        await _pump(
          tester,
          core,
          pickRange: (_, _) async =>
              DateTimeRange(start: DateTime(2026, 3, 1), end: last),
        );
        await _open(tester);
        await _search(tester, 'lunch');
        await tester.tap(find.byKey(const ValueKey('search-dates')));
        await tester.pump(kSearchDebounce);
        await tester.pumpAndSettle();
        expect(
          core.searchCalls.last.toTs,
          _ts(DateTime(last.year, last.month, last.day + 1)) - 1,
        );
      });
    }
  });

  group('opening a hit (R5)', () {
    testWidgets('selecting a hit opens its chat and jumps to its message, '
        'highlighted; another hit in the open chat jumps there', (
      tester,
    ) async {
      final core = _core();
      await _pump(tester, core);
      await _open(tester);
      await _search(tester, 'lunch');
      final target = _history[_team]![45];
      await tester.tap(find.byKey(ValueKey(_hitKey(_team, 45))));
      await tester.pumpAndSettle();
      expect(_inbox(tester).open, _team);
      expect(core.messagesAroundCalls.map((call) => call.msg.msgId), [
        target.msgId,
      ]);
      expect(
        tester.container().read(threadControllerProvider(_team)).highlighted,
        target.pk,
      );
      expect(_panel, findsOneWidget, reason: 'the hits stay');

      final other = _history[_team]![10];
      await tester.tap(find.byKey(ValueKey(_hitKey(_team, 10))));
      await tester.pumpAndSettle();
      expect(core.messagesAroundCalls.last.msg.msgId, other.msgId);
      expect(
        tester.container().read(threadControllerProvider(_team)).highlighted,
        other.pk,
      );
    });
  });
}
