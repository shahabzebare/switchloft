// Marking the open chat read (spec M3-18, R2, R3): while its thread shows
// in a visible, focused window, the app calls `markRead` when the chat has
// unread messages, and again as new messages from the other side come.
// Not while the window is blurred or hidden: what came meanwhile is marked
// read once the window is back.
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
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/platform/window_activity.dart';

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

/// The chat, with [unread] unread messages, and its history of 20.
({FakeCoreApi core, ChatRowDto row}) _core({int unread = 0}) {
  final row = fakeChat(
    pk: 1,
    lastTs: _now.millisecondsSinceEpoch ~/ 1000,
    unread: unread,
  );
  final core = FakeCoreApi(
    chats: [row],
    history: {
      row.chat: fakeHistory(
        row.chat,
        count: 20,
        end: _now.subtract(const Duration(minutes: 5)),
      ),
    },
  );
  return (core: core, row: row);
}

/// The Inbox screen on [core], in a new window's size. Returns the window's
/// focus as the app hears it.
Future<WindowActivity> _pump(WidgetTester tester, FakeCoreApi core) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final activity = WindowActivity(core);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        inboxClockProvider.overrideWithValue(() => _now),
        windowActivityProvider.overrideWithValue(activity),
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
  return activity;
}

Future<void> _open(WidgetTester tester, ChatRowDto row) async {
  await tester.tap(find.byKey(ValueKey<ChatRef>(row.chat)));
  await tester.pumpAndSettle();
}

/// The core stored its reset: the chat has no unread messages any more.
Future<void> _resetTold(
  WidgetTester tester,
  FakeCoreApi core,
  ChatRowDto row,
) async {
  final at = core.chats.indexWhere((c) => c.chat == row.chat);
  core.chats[at] = fakeChat(pk: row.pk, lastTs: row.lastTs);
  core.push([
    UiEvent.chatChanged(chat: row.chat, lastTs: row.lastTs, pk: row.pk),
  ]);
  await tester.pumpAndSettle();
}

/// A new message in the chat's thread, from the other side unless
/// [fromMe], as the core tells of it.
Future<void> _comes(
  WidgetTester tester,
  FakeCoreApi core,
  ChatRowDto row, {
  bool fromMe = false,
}) async {
  final history = core.history[row.chat]!;
  final last = history.last;
  final message = fakeMessage(
    pk: last.pk + 1,
    ts: last.ts + 30,
    body: 'new ${last.pk + 1}',
    fromMe: fromMe,
    chatId: row.chat.chatId,
  );
  history.add(message);
  core.push([
    fakeMessagesChanged(row.chat, [message.pk]),
  ]);
  await tester.pumpAndSettle();
}

void _lifecycle(WidgetTester tester, List<AppLifecycleState> states) {
  for (final state in states) {
    tester.binding.handleAppLifecycleStateChanged(state);
  }
}

void main() {
  testWidgets('R2: opening a chat with unread messages in a focused window '
      'marks it read, once', (tester) async {
    final (:core, :row) = _core(unread: 3);
    await _pump(tester, core);
    expect(core.markReadCalls, isEmpty, reason: 'no thread shows');
    await _open(tester, row);
    expect(core.markReadCalls, [row.chat]);
    await _resetTold(tester, core, row);
    expect(core.markReadCalls, [row.chat], reason: 'the reset changes none');
  });

  testWidgets('R2: a chat without unread messages is not marked read as it '
      'opens', (tester) async {
    final (:core, :row) = _core();
    await _pump(tester, core);
    await _open(tester, row);
    expect(core.markReadCalls, isEmpty);
  });

  testWidgets('R2: in a window without the focus, nothing is marked read '
      'until the window gets it', (tester) async {
    final (:core, :row) = _core(unread: 3);
    final activity = await _pump(tester, core);
    activity.focusChanged(false);
    await _open(tester, row);
    expect(core.markReadCalls, isEmpty);
    activity.focusChanged(true);
    await tester.pump();
    expect(core.markReadCalls, [row.chat]);
    activity
      ..focusChanged(false)
      ..focusChanged(true);
    await tester.pump();
    expect(core.markReadCalls, [row.chat], reason: 'nothing new to read');
  });

  testWidgets('R3: each new message from the other side, while the thread '
      'shows in a focused window, marks the chat read again; the '
      "account's own don't", (tester) async {
    final (:core, :row) = _core();
    await _pump(tester, core);
    await _open(tester, row);
    await _comes(tester, core, row);
    expect(core.markReadCalls, [row.chat]);
    await _comes(tester, core, row);
    expect(core.markReadCalls, [row.chat, row.chat]);
    await _comes(tester, core, row, fromMe: true);
    expect(core.markReadCalls, [row.chat, row.chat]);
  });

  testWidgets('R3: what comes while the window is blurred or hidden is '
      'marked read once the window is back', (tester) async {
    final (:core, :row) = _core();
    final activity = await _pump(tester, core);
    await _open(tester, row);

    activity.focusChanged(false);
    await _comes(tester, core, row);
    await _comes(tester, core, row);
    expect(core.markReadCalls, isEmpty);
    activity.focusChanged(true);
    await tester.pump();
    expect(core.markReadCalls, [row.chat]);

    _lifecycle(tester, [AppLifecycleState.inactive, AppLifecycleState.hidden]);
    await tester.pump();
    await _comes(tester, core, row);
    expect(core.markReadCalls, [row.chat]);
    _lifecycle(tester, [AppLifecycleState.inactive, AppLifecycleState.resumed]);
    await tester.pump();
    expect(core.markReadCalls, [row.chat, row.chat]);
  });

  testWidgets('a markRead that fails is logged by its type only, and the '
      'next message marks the chat read again', (tester) async {
    final logged = <String>[];
    final print = debugPrint;
    debugPrint = (message, {wrapWidth}) => logged.add('$message');
    addTearDown(() => debugPrint = print);
    final (:core, :row) = _core(unread: 3);
    core.nextMarkReadError = const BridgeError(
      code: ErrorCode.store,
      message: 'disk full at +15550000001',
    );
    await _pump(tester, core);
    await _open(tester, row);
    expect(core.markReadCalls, isEmpty, reason: 'it failed');
    expect(logged.where((line) => line.contains('BridgeError')), isNotEmpty);
    expect(logged.join('\n'), isNot(contains('15550000001')));
    await _comes(tester, core, row);
    expect(core.markReadCalls, [row.chat]);
  });
}
