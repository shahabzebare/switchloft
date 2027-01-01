// The Inbox screen on a FakeCoreApi (spec M3-09): its three panes (R1),
// rows (R3), filters (R5, AC2), live updates (R6, AC3), banner slot (R7)
// and keyboard (R8, AC4).
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/core/widgets/empty_state.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/inbox/data/inbox_repository.dart';
import 'package:switchloft/features/inbox/state/inbox_banner.dart';
import 'package:switchloft/features/inbox/state/inbox_clock.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/inbox/state/inbox_filter.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/features/thread/ui/thread_view.dart';
import 'package:switchloft/spikes/spike_flags.dart';

import '../../support/inbox_queries.dart';

final _en = lookupAppLocalizations(const Locale('en'));

/// Friday, 25 December 2026, 15:30, local time.
final _now = DateTime(2026, 12, 25, 15, 30);

int _ts(DateTime time) => time.millisecondsSinceEpoch ~/ 1000;

/// [count] chats of `default`, the newest first in the list: pk [count].
List<ChatRowDto> _chats(int count) => [
  for (var pk = 1; pk <= count; pk++)
    fakeChat(pk: pk, lastTs: _ts(_now) - 600 + pk),
];

const _office = SessionRef(serverId: 'server-1', name: 'default');
const _home = SessionRef(serverId: 'server-1', name: 'home');

/// The Inbox screen on [core], in a new window's size.
Future<void> _pump(
  WidgetTester tester,
  FakeCoreApi core, {
  bool spikes = false,
  InboxBannerBuilder? banner,
  Locale locale = const Locale('en'),
}) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        inboxClockProvider.overrideWithValue(() => _now),
        showSpikesProvider.overrideWithValue(spikes),
        if (banner != null) inboxBannerProvider.overrideWithValue(banner),
      ],
      child: MaterialApp(
        theme: switchloftTheme(Brightness.light),
        locale: locale,
        localizationsDelegates: appLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: const Scaffold(body: InboxPage()),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

Finder _row(ChatRowDto chat) => find.byKey(ValueKey<ChatRef>(chat.chat));

InboxState _state(WidgetTester tester) =>
    tester.container().read(inboxControllerProvider);

String _threadTitle(WidgetTester tester) =>
    tester.widget<Text>(find.byKey(const ValueKey('thread-title'))).data ?? '';

/// Gives the chat list the keyboard focus.
Future<void> _focusList(WidgetTester tester) async {
  tester
      .widget<Focus>(find.byKey(const ValueKey('inbox-list')))
      .focusNode!
      .requestFocus();
  await tester.pump();
}

void main() {
  group('the panes (R1)', () {
    testWidgets('the list, then the thread area with the placeholder while '
        'no chat is open', (tester) async {
      await _pump(tester, FakeCoreApi(chats: _chats(3)), spikes: true);
      final list = tester.getRect(find.byKey(const ValueKey('inbox-list')));
      final thread = tester.getRect(find.byKey(const ValueKey('thread-area')));
      expect(list.right, lessThanOrEqualTo(thread.left));
      expect(
        tester.getSize(find.byKey(const ValueKey('chat-list-pane'))).width,
        SwitchloftSizes.chatListPane,
      );
      for (final key in ['wordmark', 'tagline', 'spikes']) {
        expect(find.byKey(ValueKey(key)), findsOneWidget, reason: key);
      }
      expect(find.byType(EmptyState), findsOneWidget);
      expect(find.byKey(const ValueKey('details-drawer')), findsNothing);
    });

    testWidgets('an open chat shows its name and the jump to a date over its '
        'thread (spec M3-10), and its details drawer opens and closes', (
      tester,
    ) async {
      final chats = _chats(3);
      await _pump(tester, FakeCoreApi(chats: chats));
      await tester.tap(_row(chats[1]));
      await tester.pumpAndSettle();
      expect(_threadTitle(tester), 'Chat 2');
      expect(find.byType(ThreadView), findsOneWidget);
      expect(find.byKey(const ValueKey('jump-to-date')), findsOneWidget);
      expect(find.text(_en.threadEmpty), findsOneWidget, reason: 'no history');
      expect(find.byKey(const ValueKey('wordmark')), findsNothing);

      await tester.tap(find.byKey(const ValueKey('details-toggle')));
      await tester.pumpAndSettle();
      expect(
        tester.getSize(find.byKey(const ValueKey('details-drawer'))).width,
        SwitchloftSizes.detailsDrawer,
      );
      await tester.tap(find.byKey(const ValueKey('details-toggle')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('details-drawer')), findsNothing);
    });
  });

  group("a group's details drawer (spec M3-22)", () {
    final team = fakeChat(
      pk: 3,
      kind: ChatKindDto.group,
      displayName: 'Switchloft Team',
      lastTs: _ts(_now) - 60,
    );
    final alex = fakeChat(pk: 2, displayName: 'Alex Rivera');
    FakeCoreApi core({bool left = false}) => FakeCoreApi(
      chats: [
        if (left)
          fakeChat(
            pk: 3,
            kind: ChatKindDto.group,
            displayName: 'Switchloft Team',
            lastTs: _ts(_now) - 60,
            leftGroup: true,
          )
        else
          team,
        alex,
      ],
      groups: {
        team.chat: fakeGroupInfo(
          chat: team.chat,
          memberCount: 2,
          isMember: !left,
        ),
      },
      members: {
        team.chat: [
          fakeMember(
            id: '100000000000022@lid',
            pn: alex.chat.chatId,
            name: 'Alex Rivera',
            directChat: alex.chat,
          ),
          fakeMember(id: '100000000000001@lid', pushname: 'Me', isMe: true),
        ],
      },
    );

    testWidgets("a group's drawer shows the group (R5); Ctrl+I opens and "
        'closes it', (tester) async {
      await _pump(tester, core());
      await tester.tap(_row(team));
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyI);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      final drawer = find.byKey(const ValueKey('details-drawer'));
      expect(drawer, findsOneWidget);
      expect(
        find.descendant(
          of: drawer,
          matching: find.byKey(const ValueKey('group-drawer')),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(of: drawer, matching: find.text('Switchloft Team')),
        findsOneWidget,
      );
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyI);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pumpAndSettle();
      expect(drawer, findsNothing);
    });

    testWidgets('clicking a member opens their chat through the inbox (R7, '
        'AC5)', (tester) async {
      await _pump(tester, core());
      await tester.tap(_row(team));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('details-toggle')));
      await tester.pumpAndSettle();
      await tester.tap(
        find.byKey(const ValueKey('member-100000000000022@lid')),
      );
      await tester.pumpAndSettle();
      expect(_state(tester).open, alex.chat);
      expect(_threadTitle(tester), 'Alex Rivera');
      expect(
        find.byKey(const ValueKey('group-drawer')),
        findsNothing,
        reason: 'not a group',
      );
    });

    testWidgets('a group the account left says so under its thread (R8)', (
      tester,
    ) async {
      await _pump(tester, core(left: true));
      await tester.tap(_row(team));
      await tester.pumpAndSettle();
      final banner = find.byKey(const ValueKey('left-group-banner'));
      expect(banner, findsOneWidget);
      expect(
        find.descendant(
          of: banner,
          matching: find.text(_en.groupNoLongerMember),
        ),
        findsOneWidget,
      );
      await tester.tap(_row(alex));
      await tester.pumpAndSettle();
      expect(banner, findsNothing);
    });
  });

  group('a row (R3, R4, R9)', () {
    testWidgets('has the name, the preview, the time, both badges, the '
        "session's chip and the muted icon, at the fixed height", (
      tester,
    ) async {
      final layla = fakeChat(
        pk: 1,
        displayName: 'Layla Hassan',
        session: 'home',
        sessionColor: 2,
        lastTs: _ts(DateTime(2026, 12, 25, 9, 5)),
        preview: const PreviewDto(
          kind: MessageKindDto.voice,
          fromMe: false,
          revoked: false,
        ),
        unread: 3,
        unreadMentions: 1,
        muted: true,
      );
      await _pump(tester, FakeCoreApi(chats: [layla]));
      final row = _row(layla);
      Finder inRow(Finder finder) => find.descendant(of: row, matching: finder);
      expect(tester.getSize(row).height, SwitchloftSizes.chatRow);
      expect(inRow(find.text('Layla Hassan')), findsOneWidget);
      expect(inRow(find.text(_en.previewVoice)), findsOneWidget);
      expect(inRow(find.byIcon(Icons.mic_none)), findsOneWidget);
      expect(inRow(find.text('09:05')), findsOneWidget);
      expect(inRow(find.text('3')), findsOneWidget);
      expect(inRow(find.byIcon(Icons.alternate_email)), findsOneWidget);
      expect(inRow(find.text('home')), findsOneWidget);
      expect(inRow(find.byIcon(Icons.volume_off_outlined)), findsOneWidget);
      expect(inRow(find.byType(RepaintBoundary)), findsWidgets);
      expect(
        inRow(
          find.byWidgetPredicate(
            (widget) =>
                widget is Semantics &&
                widget.properties.label == _en.inboxMentioned,
          ),
        ),
        findsOneWidget,
      );
    });

    testWidgets('a chat without unread messages has no badges', (tester) async {
      final quiet = fakeChat(pk: 1, lastTs: _ts(DateTime(2026, 12, 24, 8)));
      await _pump(tester, FakeCoreApi(chats: [quiet]));
      expect(find.text(_en.inboxYesterday), findsOneWidget);
      expect(find.byIcon(Icons.alternate_email), findsNothing);
      expect(find.text('0'), findsNothing);
    });
  });

  group("the preview line keeps the UI's direction (R4, RTL)", () {
    /// The paragraph of [chat]'s preview line, as it is laid out.
    RenderParagraph line(WidgetTester tester, ChatRowDto chat, String text) =>
        tester.renderObject<RenderParagraph>(
          find.descendant(
            of: _row(chat),
            matching: find.byWidgetPredicate(
              (widget) =>
                  widget is RichText && widget.text.toPlainText() == text,
            ),
          ),
        );

    final group = fakeChat(
      pk: 2,
      kind: ChatKindDto.group,
      displayName: 'Switchloft Team',
      preview: const PreviewDto(
        kind: MessageKindDto.voice,
        fromMe: false,
        senderName: 'عمر خالد',
        revoked: false,
      ),
    );
    final mine = fakeChat(
      pk: 1,
      displayName: 'Sam Carter',
      preview: const PreviewDto(
        kind: MessageKindDto.image,
        text: 'The new shelves',
        fromMe: true,
        revoked: false,
      ),
    );

    testWidgets('in English, an Arabic sender stays after the start', (
      tester,
    ) async {
      await _pump(tester, FakeCoreApi(chats: [group, mine]));
      final voice = line(
        tester,
        group,
        '\u2068عمر خالد\u2069: ${_en.previewVoice}',
      );
      expect(voice.textDirection, TextDirection.ltr);
      final own = line(tester, mine, 'You: \u2068The new shelves\u2069');
      expect(own.textDirection, TextDirection.ltr);
    });

    final family = fakeChat(
      pk: 3,
      kind: ChatKindDto.group,
      displayName: 'Family',
      preview: const PreviewDto(
        kind: MessageKindDto.poll,
        text: 'Dinner on Sunday?',
        fromMe: false,
        senderName: 'Mum',
        revoked: false,
      ),
    );

    testWidgets('in Arabic, "You:" and "Mum:" stay at the start, on the '
        'right', (tester) async {
      final ar = lookupAppLocalizations(const Locale('ar'));
      await _pump(
        tester,
        FakeCoreApi(chats: [group, mine, family]),
        locale: const Locale('ar'),
      );
      // Nothing outside its isolates is strong: only the UI says rtl.
      final mum = line(
        tester,
        family,
        ar.previewSender('\u2068Mum\u2069', '\u2068Dinner on Sunday?\u2069'),
      );
      expect(mum.textDirection, TextDirection.rtl);
      final own = line(
        tester,
        mine,
        ar.previewYou('\u2068The new shelves\u2069'),
      );
      expect(own.textDirection, TextDirection.rtl);
      final voice = line(
        tester,
        group,
        ar.previewSender('\u2068عمر خالد\u2069', ar.previewVoice),
      );
      expect(voice.textDirection, TextDirection.rtl);
    });
  });

  group('the filters (R5, AC2)', () {
    testWidgets('each filter chip lists again with its query; Labels is '
        'hidden until labels are stored (#140)', (tester) async {
      final core = FakeCoreApi(chats: _chats(3));
      await _pump(tester, core);
      expect(find.byKey(const ValueKey('inbox-filter-labels')), findsNothing);
      for (final view in [
        InboxView.unread,
        InboxView.groups,
        InboxView.archived,
        InboxView.all,
      ]) {
        await tester.tap(find.byKey(ValueKey('inbox-filter-${view.name}')));
        await tester.pumpAndSettle();
        expect(
          describeQuery(core.inboxQueries.last),
          describeQuery(InboxFilter(view: view).query(limit: inboxPageSize)),
          reason: view.name,
        );
      }
      expect(core.inboxQueries, hasLength(5));
    });

    testWidgets('each session chip adds its session to the query, or takes '
        'it out', (tester) async {
      final core = FakeCoreApi(
        chats: _chats(3),
        sessions: [
          fakeSession(),
          fakeSession(name: 'home', color: 2),
        ],
      );
      await _pump(tester, core);
      Future<List<SessionRef>> tap(SessionRef session) async {
        await tester.tap(
          find.byKey(
            ValueKey('inbox-session-${session.serverId}/${session.name}'),
          ),
        );
        await tester.pumpAndSettle();
        return core.inboxQueries.last.sessions;
      }

      expect(await tap(_home), [_home]);
      expect(await tap(_office), [_office, _home]);
      expect(await tap(_home), [_office]);
      expect(await tap(_office), isEmpty);
      expect(core.inboxQueries, hasLength(5));
    });
  });

  group('live updates (R6, AC3)', () {
    testWidgets('a change of a chat below the screen moves it to the top', (
      tester,
    ) async {
      final core = FakeCoreApi(chats: _chats(120));
      await _pump(tester, core);
      final far = core.chats.firstWhere((row) => row.pk == 80);
      expect(_row(far), findsNothing, reason: 'off screen');
      final moved = fakeChat(pk: 80, lastTs: _ts(_now), unread: 1);
      core.chats[core.chats.indexOf(far)] = moved;
      core.push([
        UiEvent.chatChanged(chat: moved.chat, lastTs: moved.lastTs, pk: 80),
      ]);
      await tester.pumpAndSettle();
      final top = tester.getTopLeft(_row(moved)).dy;
      final next = tester.getTopLeft(_row(core.chats.last)).dy;
      expect(next - top, SwitchloftSizes.chatRow);
      expect(
        top,
        tester.getTopLeft(find.byKey(const ValueKey('inbox-list-view'))).dy,
      );
    });

    testWidgets('a removal of the open chat with merged_into opens and '
        'selects the survivor', (tester) async {
      final core = FakeCoreApi(chats: _chats(5));
      await _pump(tester, core);
      final lid = core.chats[4];
      final phone = core.chats[2];
      await tester.tap(_row(lid));
      await tester.pumpAndSettle();
      expect(_threadTitle(tester), 'Chat 5');
      core.chats.remove(lid);
      core.push([UiEvent.chatRemoved(chat: lid.chat, mergedInto: phone.chat)]);
      await tester.pumpAndSettle();
      expect(_row(lid), findsNothing);
      expect(_threadTitle(tester), 'Chat 3');
      expect(_state(tester).selected, phone.chat);
    });

    testWidgets('a chat whose new place is below the loaded pages while '
        'more follow leaves the list', (tester) async {
      final core = FakeCoreApi(chats: _chats(120));
      await _pump(tester, core);
      final second = core.chats.firstWhere((row) => row.pk == 119);
      expect(_row(second), findsOneWidget);
      final old = fakeChat(pk: 119, lastTs: 1);
      core.chats[core.chats.indexOf(second)] = old;
      core.push([UiEvent.chatChanged(chat: old.chat, lastTs: 1, pk: 119)]);
      await tester.pumpAndSettle();
      expect(_row(second), findsNothing);
      expect(core.chatRowsCalls, isEmpty);
    });
  });

  testWidgets('pages load as the list nears its end (R2)', (tester) async {
    final core = FakeCoreApi(chats: _chats(120));
    await _pump(tester, core);
    expect(core.inboxQueries, hasLength(1));
    await tester.drag(
      find.byKey(const ValueKey('inbox-list-view')),
      const Offset(0, -3000),
    );
    await tester.pumpAndSettle();
    expect(core.inboxQueries.length, greaterThanOrEqualTo(2));
    expect(core.inboxQueries[1].cursor, isNotNull);
  });

  testWidgets('Down twice, then Enter, opens the third chat (R8, AC4)', (
    tester,
  ) async {
    await _pump(tester, FakeCoreApi(chats: _chats(120)));
    await _focusList(tester);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(_threadTitle(tester), 'Chat 118');
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();
    expect(_state(tester).selected, fakeChat(pk: 119).chat);
    expect(_threadTitle(tester), 'Chat 118', reason: 'Up only selects');
  });

  testWidgets('the selection scrolls into view (R8)', (tester) async {
    await _pump(tester, FakeCoreApi(chats: _chats(120)));
    await _focusList(tester);
    for (var i = 0; i < 30; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    }
    await tester.pumpAndSettle();
    final selected = fakeChat(pk: 90);
    expect(_row(selected), findsOneWidget);
    final list = tester.getRect(find.byKey(const ValueKey('inbox-list-view')));
    expect(
      tester.getRect(_row(selected)).bottom,
      lessThanOrEqualTo(list.bottom),
    );
  });

  group('the banner slot (R7)', () {
    testWidgets('gets the sessions in the filter: every session, or the '
        'ones picked', (tester) async {
      final core = FakeCoreApi(
        chats: _chats(2),
        sessions: [
          fakeSession(),
          fakeSession(name: 'home', color: 2),
        ],
      );
      await _pump(
        tester,
        core,
        banner: (context, sessions) => Text(
          'banner: ${[for (final s in sessions) s.name].join(',')}',
          key: const ValueKey('stand-in'),
        ),
      );
      String banner() =>
          tester.widget<Text>(find.byKey(const ValueKey('stand-in'))).data!;
      expect(banner(), 'banner: default,home');
      await tester.tap(
        find.byKey(const ValueKey('inbox-session-server-1/home')),
      );
      await tester.pumpAndSettle();
      expect(banner(), 'banner: home');
    });

    testWidgets('shows nothing until #55', (tester) async {
      await _pump(tester, FakeCoreApi(chats: _chats(2)));
      expect(
        tester.getSize(find.byKey(const ValueKey('inbox-banner'))).height,
        0,
      );
    });
  });

  group('an empty or failed list', () {
    testWidgets('says that the filters list no chat', (tester) async {
      await _pump(tester, FakeCoreApi());
      expect(find.text(_en.inboxListEmpty), findsOneWidget);
      expect(find.byType(EmptyState), findsOneWidget, reason: 'the thread');
    });

    testWidgets('says that the chats could not be loaded, and tries again', (
      tester,
    ) async {
      final core = FakeCoreApi(chats: _chats(2));
      await _pump(tester, core);
      core.nextError = const BridgeError(
        code: ErrorCode.store,
        message: 'disk',
      );
      await tester.tap(find.byKey(const ValueKey('inbox-filter-unread')));
      await tester.pumpAndSettle();
      expect(find.text(_en.inboxLoadFailed), findsOneWidget);
      await tester.tap(find.text(_en.inboxRetry));
      await tester.pumpAndSettle();
      expect(find.text(_en.inboxLoadFailed), findsNothing);
    });
  });
}
