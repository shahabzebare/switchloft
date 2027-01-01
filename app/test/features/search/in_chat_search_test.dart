// The in-chat search bar on a FakeCoreApi (spec M3-21, R6): Ctrl/Cmd+F or
// the header's button opens it over the thread, it searches the chat 250 ms
// after typing stops, counts the hits ("n of N", "1,000+" past the cap), and
// Next (Enter, older) and Previous (Shift+Enter, newer) jump the thread to
// each hit, highlighted, paging in more hits as they run out.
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
import 'package:switchloft/features/search/data/search_repository.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';

final _en = lookupAppLocalizations(const Locale('en'));

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

final _history = fakeHistory(_chat, count: 200, end: _now);

/// A hit on message [index] of the chat's history.
SearchHitDto _hit(int index) {
  final message = _history[index];
  return SearchHitDto(
    msg: MsgRef(
      serverId: _chat.serverId,
      session: _chat.session,
      msgId: message.msgId,
    ),
    chat: _chat,
    chatName: 'Layla',
    sessionName: 'default',
    sessionColor: 0,
    senderName: 'Layla',
    ts: message.ts,
    snippet: const SnippetDto(
      text: 'lunch at one',
      highlights: [HighlightDto(start: 0, end: 5)],
    ),
  );
}

/// Hits on these messages, newest (highest index) first once searched.
FakeCoreApi _core(List<int> indices) => FakeCoreApi(
  chats: [fakeChat(pk: 1, chatId: _chat.chatId, displayName: 'Layla')],
  sessions: [fakeSession()],
  history: {_chat: _history},
  searchHits: [for (final index in indices) _hit(index)],
);

/// The Inbox screen on [core], with the chat open.
Future<void> _pump(
  WidgetTester tester,
  FakeCoreApi core, {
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
  tester.container().read(inboxControllerProvider.notifier).open(_chat);
  await tester.pumpAndSettle();
}

Finder get _bar => find.byKey(const ValueKey('in-chat-search'));
Finder get _field => find.byKey(const ValueKey('in-chat-search-field'));

String _counter(WidgetTester tester) =>
    tester
        .widget<Text>(find.byKey(const ValueKey('in-chat-search-counter')))
        .data ??
    '';

/// Opens the bar with the header's button and searches for [text].
Future<void> _search(WidgetTester tester, String text) async {
  await tester.tap(find.byTooltip(_en.inChatSearchOpen));
  await tester.pumpAndSettle();
  await tester.enterText(_field, text);
  await tester.pump(kSearchDebounce);
  await tester.pumpAndSettle();
}

/// The message the thread jumped to last, by its index in the history.
int _jumpedTo(FakeCoreApi core) => _history.indexWhere(
  (m) => m.msgId == core.messagesAroundCalls.last.msg.msgId,
);

int? _highlighted(WidgetTester tester) =>
    tester.container().read(threadControllerProvider(_chat)).highlighted;

Future<void> _key(
  WidgetTester tester,
  LogicalKeyboardKey key, {
  bool shift = false,
}) async {
  if (shift) await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
  await tester.sendKeyEvent(key);
  if (shift) await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
  await tester.pumpAndSettle();
}

void main() {
  for (final platform in [TargetPlatform.linux, TargetPlatform.macOS]) {
    testWidgets('${platform == TargetPlatform.macOS ? 'Cmd' : 'Ctrl'}+F in '
        'the inbox opens the bar over the open thread on ${platform.name}, '
        'ready to type; Escape closes it', (tester) async {
      debugDefaultTargetPlatformOverride = platform;
      try {
        await _pump(tester, _core([10]));
        expect(_bar, findsNothing);
        final modifier = platform == TargetPlatform.macOS
            ? LogicalKeyboardKey.metaLeft
            : LogicalKeyboardKey.controlLeft;
        await tester.sendKeyDownEvent(modifier);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyF);
        await tester.sendKeyUpEvent(modifier);
        await tester.pumpAndSettle();
        expect(_bar, findsOneWidget);
        final field = tester.widget<EditableText>(
          find.descendant(of: _field, matching: find.byType(EditableText)),
        );
        expect(field.focusNode.hasFocus, isTrue);
        await _key(tester, LogicalKeyboardKey.escape);
        expect(_bar, findsNothing);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }

  testWidgets('the bar searches the chat 250 ms after typing stops, counts '
      'the hits and jumps to the newest, highlighted', (tester) async {
    final core = _core([40, 120, 80]);
    await _pump(tester, core);
    await tester.tap(find.byTooltip(_en.inChatSearchOpen));
    await tester.pumpAndSettle();
    await tester.enterText(_field, 'lun');
    await tester.pump(const Duration(milliseconds: 200));
    await tester.enterText(_field, 'lunch');
    await tester.pump(const Duration(milliseconds: 200));
    expect(core.searchCalls, isEmpty);
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pumpAndSettle();
    expect(core.searchCalls, hasLength(1));
    expect(core.searchCalls.single.chat, _chat);
    expect(core.searchCalls.single.text, 'lunch');
    expect(_counter(tester), '1 of 3');
    expect(_jumpedTo(core), 120);
    expect(_highlighted(tester), _history[120].pk);
  });

  testWidgets('Enter goes to the next hit, which is older, and Shift+Enter '
      'to the previous, newer; the buttons do the same; each is a jump', (
    tester,
  ) async {
    final core = _core([40, 120, 80]);
    await _pump(tester, core);
    await _search(tester, 'lunch');
    expect(_jumpedTo(core), 120);

    await _key(tester, LogicalKeyboardKey.enter);
    expect(_counter(tester), '2 of 3');
    expect(_jumpedTo(core), 80);
    expect(_highlighted(tester), _history[80].pk);

    await _key(tester, LogicalKeyboardKey.enter);
    expect(_counter(tester), '3 of 3');
    expect(_jumpedTo(core), 40);

    final jumps = core.messagesAroundCalls.length;
    await _key(tester, LogicalKeyboardKey.enter);
    expect(_counter(tester), '3 of 3', reason: 'the oldest hit is the last');
    expect(core.messagesAroundCalls, hasLength(jumps));

    await _key(tester, LogicalKeyboardKey.enter, shift: true);
    expect(_counter(tester), '2 of 3');
    expect(_jumpedTo(core), 80);

    await tester.tap(find.byTooltip(_en.inChatSearchPrevious));
    await tester.pumpAndSettle();
    expect(_counter(tester), '1 of 3');
    expect(_jumpedTo(core), 120);

    await tester.tap(find.byTooltip(_en.inChatSearchNext));
    await tester.pumpAndSettle();
    expect(_counter(tester), '2 of 3');
    expect(_jumpedTo(core), 80);
  });

  testWidgets('past the hits loaded, Next loads the next page of the search '
      'and jumps to its first', (tester) async {
    final core = _core([10, 20, 30, 40, 50]);
    await _pump(tester, core, pageSize: 2);
    await _search(tester, 'lunch');
    expect(_counter(tester), '1 of 5');
    expect(core.searchCalls, hasLength(1));
    await _key(tester, LogicalKeyboardKey.enter);
    expect(_jumpedTo(core), 40);
    await _key(tester, LogicalKeyboardKey.enter);
    expect(core.searchCalls, hasLength(2));
    expect(core.searchCalls.last.cursor, isNotNull);
    expect(core.searchCalls.last.chat, _chat);
    expect(_counter(tester), '3 of 5');
    expect(_jumpedTo(core), 30);
  });

  testWidgets('a count at the cap shows 1,000+', (tester) async {
    final core = _core([for (var i = 0; i < 200; i++) i]);
    // The fake counts 200; the core counts up to 1,000.
    core.searchHits.addAll([for (var i = 0; i < 900; i++) _hit(i % 200)]);
    await _pump(tester, core);
    await _search(tester, 'lunch');
    expect(_counter(tester), '1 of 1,000+');
  });

  testWidgets('nothing found says so, and nothing jumps', (tester) async {
    final core = _core([10]);
    await _pump(tester, core);
    await _search(tester, 'nothing');
    expect(_counter(tester), _en.inChatSearchNoResults);
    expect(core.messagesAroundCalls, isEmpty);
  });
}
