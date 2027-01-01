// Avatars in the inbox (spec M3-17): the list asks for the avatars of the
// rows that show once scrolling has stopped (R2, AC4), and a row shows its
// picture when the core has one (R4).
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/core/widgets/visible_rows.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/inbox/state/inbox_clock.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

/// [count] chats of `default`, the newest first in the list: pk [count].
List<ChatRowDto> _chats(int count) => [
  for (var pk = 1; pk <= count; pk++)
    fakeChat(pk: pk, lastTs: _now.millisecondsSinceEpoch ~/ 1000 - 600 + pk),
];

/// The Inbox screen on [core], in a new window's size, once the first rows
/// have asked for their avatars.
Future<void> _pump(WidgetTester tester, FakeCoreApi core) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        inboxClockProvider.overrideWithValue(() => _now),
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
  await tester.pump(visibleRowsSettle);
}

Finder get _list => find.byKey(const ValueKey('inbox-list-view'));

/// The chats of the rows that show now, by where the list is.
List<ChatRef> _shown(WidgetTester tester) {
  final position = tester
      .state<ScrollableState>(
        find.descendant(of: _list, matching: find.byType(Scrollable)),
      )
      .position;
  const extent = SwitchloftSizes.chatRow;
  final entries = tester.container().read(inboxControllerProvider).entries;
  final start = (position.pixels / extent).floor();
  final end = ((position.pixels + position.viewportDimension) / extent)
      .ceil()
      .clamp(start, entries.length);
  return [for (final entry in entries.sublist(start, end)) entry.chat];
}

void main() {
  testWidgets('the rows that show first ask for their avatars once', (
    tester,
  ) async {
    final core = FakeCoreApi(chats: _chats(500));
    await _pump(tester, core);

    expect(core.ensureAvatarsCalls, hasLength(1));
    expect(core.ensureAvatarsCalls.single, _shown(tester));
    expect(core.ensureAvatarsCalls.single.first, _chats(500).last.chat);
  });

  testWidgets('AC4: a fling through 500 rows asks nothing while it scrolls, '
      'then once for the rows that show when it stops', (tester) async {
    final core = FakeCoreApi(chats: _chats(500));
    await _pump(tester, core);
    core.ensureAvatarsCalls.clear();

    await tester.fling(_list, const Offset(0, -6000), 8000);
    var frames = 0;
    while (tester.binding.hasScheduledFrame) {
      await tester.pump(const Duration(milliseconds: 16));
      frames += 1;
      expect(core.ensureAvatarsCalls, isEmpty, reason: 'frame $frames');
    }
    expect(frames, greaterThan(20), reason: 'it scrolled for a while');
    await tester.pump(visibleRowsSettle);

    expect(core.ensureAvatarsCalls, hasLength(1));
    final asked = core.ensureAvatarsCalls.single;
    expect(asked, _shown(tester));
    final position = tester
        .state<ScrollableState>(
          find.descendant(of: _list, matching: find.byType(Scrollable)),
        )
        .position;
    expect(position.pixels, greaterThan(5000), reason: 'it went far');
  });

  testWidgets('scrolling again before it settles starts the wait again', (
    tester,
  ) async {
    final core = FakeCoreApi(chats: _chats(500));
    await _pump(tester, core);
    core.ensureAvatarsCalls.clear();

    await tester.drag(_list, const Offset(0, -300));
    await tester.pump(const Duration(milliseconds: 150));
    await tester.drag(_list, const Offset(0, -300));
    await tester.pump(const Duration(milliseconds: 150));
    expect(core.ensureAvatarsCalls, isEmpty);
    await tester.pump(const Duration(milliseconds: 60));

    expect(core.ensureAvatarsCalls, hasLength(1));
    expect(core.ensureAvatarsCalls.single, _shown(tester));
  });

  testWidgets('a chat that moves into view without a scroll asks for its '
      'avatar (PR #251 review)', (tester) async {
    final core = FakeCoreApi(chats: _chats(120));
    await _pump(tester, core);
    core.ensureAvatarsCalls.clear();
    final far = core.chats.firstWhere((row) => row.pk == 80);
    final moved = fakeChat(pk: 80, lastTs: _now.millisecondsSinceEpoch ~/ 1000);
    core.chats[core.chats.indexOf(far)] = moved;

    core.push([
      UiEvent.chatChanged(chat: moved.chat, lastTs: moved.lastTs, pk: 80),
    ]);
    await tester.pumpAndSettle();
    await tester.pump(visibleRowsSettle);

    expect(core.ensureAvatarsCalls, hasLength(1));
    expect(core.ensureAvatarsCalls.single.first, moved.chat);
    expect(core.ensureAvatarsCalls.single, _shown(tester));
  });

  testWidgets('a taller window asks for the rows it shows now (PR #251 '
      'review)', (tester) async {
    final core = FakeCoreApi(chats: _chats(120));
    await _pump(tester, core);
    final before = core.ensureAvatarsCalls.single.length;
    core.ensureAvatarsCalls.clear();

    tester.view.physicalSize = Size(
      kDefaultWindowSize.width,
      kDefaultWindowSize.height + 400,
    );
    await tester.pumpAndSettle();
    await tester.pump(visibleRowsSettle);

    expect(core.ensureAvatarsCalls, hasLength(1));
    expect(core.ensureAvatarsCalls.single.length, greaterThan(before));
    expect(core.ensureAvatarsCalls.single, _shown(tester));
  });

  testWidgets('a list that goes away shows nothing any more (PR #251 '
      'review)', (tester) async {
    final core = FakeCoreApi(chats: _chats(50));
    await _pump(tester, core);
    expect(core.ensureAvatarsCalls.single, isNotEmpty);

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();

    expect(core.ensureAvatarsCalls, hasLength(2));
    expect(core.ensureAvatarsCalls.last, isEmpty);
  });

  testWidgets('R4: a row with a picture shows it', (tester) async {
    final chats = [
      fakeChat(pk: 1, displayName: 'Lina Haddad', avatarPath: '/tmp/a.jpg'),
      fakeChat(pk: 2, displayName: 'Omar Said'),
    ];
    await _pump(tester, FakeCoreApi(chats: chats));

    final pictured = find.descendant(
      of: find.byKey(ValueKey<ChatRef>(chats.first.chat)),
      matching: find.byType(Image),
    );
    expect(pictured, findsOneWidget);
    final placeholder = find.descendant(
      of: find.byKey(ValueKey<ChatRef>(chats.last.chat)),
      matching: find.text('OS'),
    );
    expect(placeholder, findsOneWidget);
  });
}
