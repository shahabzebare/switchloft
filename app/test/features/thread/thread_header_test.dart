// The thread header's menu (spec M3-18, R4, AC3): while "Send read
// receipts" is off, it offers "Mark as read on phone", which asks the core
// for one read, whatever the setting says; while it is on, there is no
// menu. It is reachable by keyboard, says when the read didn't go, and
// asks nothing more while one is on its way.
import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/inbox/state/inbox_clock.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/features/settings/state/privacy.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';

final _en = lookupAppLocalizations(const Locale('en'));

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

final _menu = find.byKey(const ValueKey('thread-menu'));
final _item = find.byKey(const ValueKey('mark-read-on-phone'));

/// The Inbox screen on [core], with read receipts as [sendReadReceipts],
/// and [row]'s thread open.
Future<ProviderContainer> _open(
  WidgetTester tester,
  FakeCoreApi core,
  ChatRowDto row, {
  required bool sendReadReceipts,
}) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        inboxClockProvider.overrideWithValue(() => _now),
        startupSettingsProvider.overrideWithValue(
          StartupSettings(
            privacy: PrivacySettings(sendReadReceipts: sendReadReceipts),
          ),
        ),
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
  await tester.tap(find.byKey(ValueKey<ChatRef>(row.chat)));
  await tester.pumpAndSettle();
  return tester.container();
}

({FakeCoreApi core, ChatRowDto row}) _core() {
  final row = fakeChat(pk: 1, lastTs: _now.millisecondsSinceEpoch ~/ 1000);
  return (core: FakeCoreApi(chats: [row]), row: row);
}

Future<void> _pick(WidgetTester tester) async {
  await tester.tap(_menu);
  await tester.pumpAndSettle();
  await tester.tap(_item);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('with read receipts on, the thread has no menu', (tester) async {
    final (:core, :row) = _core();
    await _open(tester, core, row, sendReadReceipts: true);
    expect(find.byKey(const ValueKey('thread-title')), findsOneWidget);
    expect(_menu, findsNothing);
  });

  testWidgets('with read receipts off, "Mark as read on phone" asks the core '
      'for one read of the open chat (AC3)', (tester) async {
    final (:core, :row) = _core();
    await _open(tester, core, row, sendReadReceipts: false);
    expect(_menu, findsOneWidget);
    expect(
      tester.getSemantics(find.byTooltip(_en.threadMenu)),
      isSemantics(
        tooltip: _en.threadMenu,
        isButton: true,
        hasTapAction: true,
        isFocusable: true,
        isEnabled: true,
      ),
    );
    await tester.tap(_menu);
    await tester.pumpAndSettle();
    expect(
      find.descendant(
        of: _item,
        matching: find.text(_en.threadMarkReadOnPhone),
      ),
      findsOneWidget,
    );
    await tester.tap(_item);
    await tester.pumpAndSettle();
    expect(core.markReadOnPhoneCalls, [row.chat]);
    expect(find.text(_en.threadMarkReadOnPhoneFailed), findsNothing);
  });

  testWidgets('the menu comes and goes with the setting', (tester) async {
    final (:core, :row) = _core();
    final container = await _open(tester, core, row, sendReadReceipts: true);
    final privacy = container.read(privacySettingsProvider.notifier);
    await privacy.setSendReadReceipts(false);
    await tester.pumpAndSettle();
    expect(_menu, findsOneWidget);
    await privacy.setSendReadReceipts(true);
    await tester.pumpAndSettle();
    expect(_menu, findsNothing);
  });

  testWidgets('the menu is reachable by keyboard: Tab to it, Enter opens it '
      'and picks the item', (tester) async {
    final (:core, :row) = _core();
    await _open(tester, core, row, sendReadReceipts: false);
    final node = Focus.of(tester.element(find.byIcon(Icons.more_vert)));
    for (var i = 0; i < 60 && !node.hasFocus; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    expect(node.hasFocus, isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(_item, findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(core.markReadOnPhoneCalls, [row.chat]);
  });

  testWidgets('while a read is on its way, the item is off: a second tap '
      'asks nothing', (tester) async {
    final (:core, :row) = _core();
    await _open(tester, core, row, sendReadReceipts: false);
    final hold = core.holdMarkReadOnPhone = Completer<void>();
    await _pick(tester);
    expect(core.markReadOnPhoneCalls, [row.chat]);
    await tester.tap(_menu);
    await tester.pumpAndSettle();
    expect(tester.widget<PopupMenuItem<Object?>>(_item).enabled, isFalse);
    await tester.tap(_item, warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(core.markReadOnPhoneCalls, [row.chat], reason: 'one on its way');
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();

    hold.complete();
    core.holdMarkReadOnPhone = null;
    await tester.pumpAndSettle();
    await _pick(tester);
    expect(core.markReadOnPhoneCalls, [row.chat, row.chat]);
    expect(find.text(_en.threadMarkReadOnPhoneFailed), findsNothing);
  });

  testWidgets('a read that fails, or that could not go, says so', (
    tester,
  ) async {
    final (:core, :row) = _core();
    await _open(tester, core, row, sendReadReceipts: false);
    core.nextError = const BridgeError(
      code: ErrorCode.server,
      message: 'server error (500)',
    );
    await _pick(tester);
    expect(find.text(_en.threadMarkReadOnPhoneFailed), findsOneWidget);
    ScaffoldMessenger.of(tester.element(_menu)).removeCurrentSnackBar();
    await tester.pumpAndSettle();

    core.markReadOnPhoneResult = false;
    await _pick(tester);
    expect(core.markReadOnPhoneCalls, [row.chat]);
    expect(find.text(_en.threadMarkReadOnPhoneFailed), findsOneWidget);
  });
}
