// The Servers screen (spec M1-20): the cards (R1), the sessions of the
// selected server, live (R2, AC3), removing a server (R8, AC5), and the
// call to action and the rail's dots with no server or several (R9).
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/core/widgets/empty_state.dart';
import 'package:switchloft/features/inbox/ui/inbox_page.dart';
import 'package:switchloft/features/servers/ui/add_server_dialog.dart';
import 'package:switchloft/features/servers/ui/server_card.dart';
import 'package:switchloft/features/servers/ui/sessions_pane.dart';
import 'package:switchloft/features/servers/ui/tone.dart';

import '../../support/switchloft_app.dart';

final _en = lookupAppLocalizations(const Locale('en'));

/// Counts what the screens ask the core.
class _CountingCore extends FakeCoreApi {
  _CountingCore({super.servers, super.sessions});

  int sessionLists = 0;
  final List<String> removed = [];

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) {
    sessionLists++;
    return super.listSessions(serverId: serverId);
  }

  @override
  Future<void> removeServer(String id) {
    removed.add(id);
    return super.removeServer(id);
  }
}

/// The app on the Servers screen.
Future<void> _pumpServers(WidgetTester tester, CoreApi core) async {
  final container = await pumpSwitchloft(tester, core: core);
  container.read(routerProvider).go(AppDestination.servers.path);
  await tester.pumpAndSettle();
}

Finder _card(String id) => find.byKey(ValueKey('server-card-$id'));

Finder _inCard(String id, Finder finder) =>
    find.descendant(of: _card(id), matching: finder);

Tone _cardTone(WidgetTester tester, String id) =>
    tester.widget<ConnectionDot>(_inCard(id, find.byType(ConnectionDot))).tone;

void main() {
  group('a card for each server (R1)', () {
    testWidgets('shows the name, the host in mono, the engine, the version '
        'and the session count', (tester) async {
      await _pumpServers(
        tester,
        FakeCoreApi(
          servers: [
            fakeServer(sessionCount: 3),
            fakeServer(
              id: 'server-2',
              name: 'Lab',
              baseUrl: 'http://localhost:3000',
              engine: EngineDto.noweb,
              version: null,
              sessionCount: 1,
            ),
          ],
        ),
      );
      expect(_card('server-1'), findsOneWidget);
      expect(_card('server-2'), findsOneWidget);

      expect(_inCard('server-1', find.text('Office')), findsOneWidget);
      final host = tester.widget<Text>(
        _inCard('server-1', find.text('waha.example.com')),
      );
      expect(host.style?.fontFamily, SwitchloftFonts.mono);
      expect(_inCard('server-1', find.textContaining('GOWS')), findsOneWidget);
      expect(
        _inCard('server-1', find.textContaining('2026.10.1')),
        findsOneWidget,
      );
      expect(
        _inCard('server-1', find.text(_en.serversSessionCount(3))),
        findsOneWidget,
      );

      expect(_inCard('server-2', find.text('localhost:3000')), findsOneWidget);
      expect(_inCard('server-2', find.textContaining('NOWEB')), findsOneWidget);
      expect(
        _inCard('server-2', find.textContaining(_en.serversVersionUnknown)),
        findsOneWidget,
      );
      expect(
        _inCard('server-2', find.text(_en.serversSessionCount(1))),
        findsOneWidget,
      );
    });

    testWidgets('shows the tier only for a version older than 2026.6.1', (
      tester,
    ) async {
      const old = ServerDto(
        id: 'old',
        name: 'Old',
        baseUrl: 'https://old.example.com',
        engine: EngineDto.gows,
        version: '2026.5.2',
        tier: TierDto.plus,
        connection: ConnectionDto.connected(),
        insecureHttp: false,
        sessionCount: 0,
      );
      await _pumpServers(tester, FakeCoreApi(servers: [fakeServer(), old]));
      expect(_inCard('old', find.textContaining('Plus')), findsOneWidget);
      expect(_inCard('server-1', find.textContaining('Core')), findsNothing);
      expect(_inCard('server-1', find.textContaining('Plus')), findsNothing);
    });

    testWidgets('the dot is ok, warn or crit by the connection', (
      tester,
    ) async {
      const states = {
        'connected': (ConnectionDto.connected(), Tone.ok),
        'connecting': (ConnectionDto.connecting(), Tone.warn),
        'reconnecting': (
          ConnectionDto.reconnecting(
            attempt: 2,
            reason: DisconnectReasonDto.network(),
          ),
          Tone.warn,
        ),
        'auth': (ConnectionDto.authFailed(), Tone.crit),
        'key': (ConnectionDto.keyMissing(), Tone.crit),
      };
      await _pumpServers(
        tester,
        FakeCoreApi(
          servers: [
            for (final MapEntry(:key, value: (connection, _)) in states.entries)
              fakeServer(id: key, connection: connection),
          ],
        ),
      );
      for (final MapEntry(:key, value: (_, tone)) in states.entries) {
        expect(_cardTone(tester, key), tone, reason: key);
      }
      final dot = tester.widget<Container>(
        find.descendant(
          of: _inCard('auth', find.byType(ConnectionDot)),
          matching: find.byType(Container),
        ),
      );
      expect(
        (dot.decoration! as BoxDecoration).color,
        SwitchloftColors.light.crit,
      );
    });

    testWidgets('shows the http badge when the server is insecure_http', (
      tester,
    ) async {
      await _pumpServers(
        tester,
        FakeCoreApi(
          servers: [
            fakeServer(),
            fakeServer(
              id: 'plain',
              baseUrl: 'http://10.0.0.5:3000',
              insecureHttp: true,
            ),
          ],
        ),
      );
      expect(
        _inCard('plain', find.text(_en.serversInsecureBadge)),
        findsOneWidget,
      );
      expect(
        _inCard('server-1', find.text(_en.serversInsecureBadge)),
        findsNothing,
      );
    });

    testWidgets('a ServerChanged updates the card live', (tester) async {
      final core = FakeCoreApi(servers: [fakeServer()]);
      await _pumpServers(tester, core);
      core.push([
        UiEvent.serverChanged(
          fakeServer(
            name: 'Renamed',
            sessionCount: 4,
            connection: const ConnectionDto.authFailed(),
          ),
        ),
      ]);
      await tester.pump();
      expect(_inCard('server-1', find.text('Renamed')), findsOneWidget);
      expect(
        _inCard('server-1', find.text(_en.serversSessionCount(4))),
        findsOneWidget,
      );
      expect(_cardTone(tester, 'server-1'), Tone.crit);
    });
  });

  group("the selected server's sessions (R2)", () {
    SessionDto session(
      String name, {
      SessionStatusDto status = const SessionStatusDto.working(),
      String? meId,
      String? pushName,
    }) => SessionDto(
      serverId: 'server-1',
      name: name,
      status: status,
      statusData: const StatusDataDto.none(),
      meId: meId,
      mePushname: pushName,
      unreadChats: 0,
      unreadMessages: 0,
      unreadMentions: 0,
    );

    Finder row(String name) =>
        find.byKey(ValueKey('session-row-server-1/$name'));

    SessionStatusChip chip(WidgetTester tester, String name) =>
        tester.widget<SessionStatusChip>(
          find.byKey(ValueKey('session-chip-server-1/$name')),
        );

    Future<_CountingCore> pumpSelected(WidgetTester tester) async {
      final core = _CountingCore(
        servers: [
          fakeServer(sessionCount: 3),
          fakeServer(id: 'server-2', name: 'Home'),
        ],
        sessions: [
          session('default', meId: '11111111111@c.us', pushName: 'Sales desk'),
          session('support', status: const SessionStatusDto.stopped()),
          session('qr', status: const SessionStatusDto.scanQrCode()),
          fakeSession(serverId: 'server-2', name: 'elsewhere'),
        ],
      );
      await _pumpServers(tester, core);
      expect(find.text(_en.serversSelectHint), findsOneWidget);
      await tester.tap(_card('server-1'));
      await tester.pumpAndSettle();
      return core;
    }

    testWidgets("lists the name, a status chip, and the account's push name "
        'and number', (tester) async {
      await pumpSelected(tester);
      expect(find.text(_en.serversSelectHint), findsNothing);
      for (final name in ['default', 'support', 'qr']) {
        expect(row(name), findsOneWidget, reason: name);
        expect(
          find.descendant(of: row(name), matching: find.text(name)),
          findsOneWidget,
        );
      }
      expect(row('elsewhere'), findsNothing);
      expect(
        find.descendant(of: row('default'), matching: find.text('Sales desk')),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: row('default'),
          matching: find.text('+11111111111'),
        ),
        findsOneWidget,
      );
      expect(chip(tester, 'default').status, const SessionStatusDto.working());
      expect(
        find.descendant(
          of: row('default'),
          matching: find.text(_en.serversSessionWorking),
        ),
        findsOneWidget,
      );
      expect(
        find.descendant(
          of: row('qr'),
          matching: find.text(_en.serversSessionNeedsAction),
        ),
        findsOneWidget,
      );
    });

    testWidgets('chip colors follow research §2.1', (tester) async {
      Tone tone(SessionStatusDto status) => sessionChipStyle(status).tone;
      expect(tone(const SessionStatusDto.working()), Tone.ok);
      expect(tone(const SessionStatusDto.starting()), Tone.idle);
      expect(sessionChipStyle(const SessionStatusDto.starting()).busy, isTrue);
      expect(sessionChipStyle(const SessionStatusDto.working()).busy, isFalse);
      expect(tone(const SessionStatusDto.scanQrCode()), Tone.warn);
      expect(tone(const SessionStatusDto.passkeyRequired()), Tone.warn);
      expect(
        tone(const SessionStatusDto.passkeyConfirmationRequired()),
        Tone.warn,
      );
      expect(tone(const SessionStatusDto.failed()), Tone.crit);
      expect(tone(const SessionStatusDto.stopped()), Tone.idle);

      String label(SessionStatusDto status) =>
          sessionChipStyle(status).label(_en);
      expect(
        label(const SessionStatusDto.passkeyRequired()),
        _en.serversSessionNeedsAction,
      );
      expect(
        label(const SessionStatusDto.scanQrCode()),
        _en.serversSessionNeedsAction,
      );
      expect(label(const SessionStatusDto.failed()), _en.serversSessionFailed);
      expect(
        label(const SessionStatusDto.stopped()),
        _en.serversSessionStopped,
      );
      expect(
        label(const SessionStatusDto.starting()),
        _en.serversSessionStarting,
      );
      expect(
        label(const SessionStatusDto.unknown(status: 'NEW')),
        _en.serversSessionUnknown,
      );
    });

    testWidgets('a pushed SessionStatus updates only its own chip (AC3)', (
      tester,
    ) async {
      final core = await pumpSelected(tester);
      // The Inbox, the first screen, lists the sessions for its chips once
      // (M3-09): count from here.
      final listed = core.sessionLists;
      final builds = <Key?, int>{};
      debugOnRebuildDirtyWidget = (element, _) {
        if (element.widget is SessionStatusChip) {
          builds.update(element.widget.key, (n) => n + 1, ifAbsent: () => 1);
        }
      };
      try {
        core.push([
          const UiEvent.sessionStatus(
            session: SessionRef(serverId: 'server-1', name: 'support'),
            status: SessionStatusDto.failed(),
            statusData: StatusDataDto.none(),
          ),
        ]);
        await tester.pump();
      } finally {
        debugOnRebuildDirtyWidget = null;
      }
      expect(builds, {const ValueKey('session-chip-server-1/support'): 1});
      expect(chip(tester, 'support').status, const SessionStatusDto.failed());
      expect(chip(tester, 'default').status, const SessionStatusDto.working());
      expect(core.sessionLists, listed, reason: 'never by reloading');
    });

    testWidgets('a SessionUpsert adds a row and a SessionRemoved drops one, '
        'live', (tester) async {
      final core = await pumpSelected(tester);
      // The Inbox, the first screen, lists the sessions for its chips once
      // (M3-09): count from here.
      final listed = core.sessionLists;
      core.push([
        UiEvent.sessionUpsert(session('new', pushName: 'New desk')),
        const UiEvent.sessionRemoved(
          SessionRef(serverId: 'server-1', name: 'qr'),
        ),
      ]);
      await tester.pump();
      expect(row('new'), findsOneWidget);
      expect(find.text('New desk'), findsOneWidget);
      expect(row('qr'), findsNothing);
      expect(core.sessionLists, listed, reason: 'never by reloading');
    });

    // The core owns the count. After it stores a new or removed session, it
    // sends the session's event and then the server's new count
    // (Pump::tell_new_count; core test
    // the_ui_hears_how_many_sessions_a_server_has_when_that_changes). The
    // card follows that ServerChanged, so the card and the pane agree.
    testWidgets('the card counts what the pane lists, as the core tells it '
        '(R1, R2)', (tester) async {
      final core = await pumpSelected(tester);
      // The Inbox, the first screen, lists the sessions for its chips once
      // (M3-09): count from here.
      final listed = core.sessionLists;
      Finder count(int n) =>
          _inCard('server-1', find.text(_en.serversSessionCount(n)));
      expect(count(3), findsOneWidget);

      core.push([
        UiEvent.sessionUpsert(session('new', pushName: 'New desk')),
        UiEvent.serverChanged(fakeServer(sessionCount: 4)),
      ]);
      await tester.pump();
      expect(row('new'), findsOneWidget);
      expect(count(4), findsOneWidget);

      core.push([
        const UiEvent.sessionRemoved(
          SessionRef(serverId: 'server-1', name: 'qr'),
        ),
        UiEvent.serverChanged(fakeServer(sessionCount: 3)),
      ]);
      await tester.pump();
      expect(row('qr'), findsNothing);
      expect(count(3), findsOneWidget);
      expect(core.sessionLists, listed, reason: 'never by reloading');
    });

    testWidgets('a STARTING session shows a spinner in its chip', (
      tester,
    ) async {
      final core = await pumpSelected(tester);
      core.push([
        const UiEvent.sessionStatus(
          session: SessionRef(serverId: 'server-1', name: 'support'),
          status: SessionStatusDto.starting(),
          statusData: StatusDataDto.none(),
        ),
      ]);
      await tester.pump();
      expect(
        find.descendant(
          of: find.byKey(const ValueKey('session-chip-server-1/support')),
          matching: find.byType(CircularProgressIndicator),
        ),
        findsOneWidget,
      );
    });

    testWidgets('selecting another card shows its sessions', (tester) async {
      await pumpSelected(tester);
      await tester.tap(_card('server-2'));
      await tester.pumpAndSettle();
      expect(
        find.byKey(const ValueKey('session-row-server-2/elsewhere')),
        findsOneWidget,
      );
      expect(row('default'), findsNothing);
    });

    testWidgets('a server without sessions says so', (tester) async {
      await _pumpServers(tester, FakeCoreApi(servers: [fakeServer()]));
      await tester.tap(_card('server-1'));
      await tester.pumpAndSettle();
      expect(find.text(_en.serversSessionsEmpty), findsOneWidget);
    });
  });

  group('remove asks first (R8, AC5)', () {
    Future<_CountingCore> openRemove(WidgetTester tester) async {
      final core = _CountingCore(
        servers: [
          fakeServer(),
          fakeServer(id: 'server-2', name: 'Home'),
        ],
        sessions: [fakeSession()],
      );
      await _pumpServers(tester, core);
      await tester.tap(_card('server-1'));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('server-remove')));
      await tester.pumpAndSettle();
      return core;
    }

    testWidgets('says what it deletes, and that the server does not change', (
      tester,
    ) async {
      await openRemove(tester);
      expect(find.text(_en.serversRemoveTitle('Office')), findsOneWidget);
      expect(find.text(_en.serversRemoveMessage), findsOneWidget);
      expect(_en.serversRemoveMessage, contains('API key'));
      expect(_en.serversRemoveMessage, contains('cached data'));
      expect(_en.serversRemoveMessage, contains("don't change"));
    });

    testWidgets('Cancel calls nothing', (tester) async {
      final core = await openRemove(tester);
      await tester.tap(find.text(_material.cancelButtonLabel));
      await tester.pumpAndSettle();
      expect(core.removed, isEmpty);
      expect(_card('server-1'), findsOneWidget);
      expect(find.text(_en.serversRemoveMessage), findsNothing);
    });

    testWidgets('Esc calls nothing', (tester) async {
      final core = await openRemove(tester);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(core.removed, isEmpty);
      expect(_card('server-1'), findsOneWidget);
    });

    testWidgets('Remove calls remove_server and drops the card', (
      tester,
    ) async {
      final core = await openRemove(tester);
      await tester.tap(find.byKey(const ValueKey('remove-server-confirm')));
      await tester.pumpAndSettle();
      expect(core.removed, ['server-1']);
      expect(_card('server-1'), findsNothing);
      expect(_card('server-2'), findsOneWidget);
      expect(find.text(_en.serversSelectHint), findsOneWidget);
    });

    testWidgets('a failed remove says why and keeps the card', (tester) async {
      final core = await openRemove(tester);
      core.nextError = const BridgeError(
        code: ErrorCode.keychain,
        message: 'locked',
      );
      await tester.tap(find.byKey(const ValueKey('remove-server-confirm')));
      await tester.pumpAndSettle();
      expect(_card('server-1'), findsOneWidget);
      expect(find.text(_en.serversErrorOther('keychain')), findsOneWidget);
    });
  });

  group('no servers (R9)', () {
    testWidgets('Servers shows the call to action, which opens the dialog', (
      tester,
    ) async {
      await _pumpServers(tester, FakeCoreApi());
      expect(find.text(_en.serversAddFirstTitle), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('add-first-server')));
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsOneWidget);
    });

    testWidgets('Inbox shows the call to action, which opens the dialog', (
      tester,
    ) async {
      await pumpSwitchloft(tester);
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byType(InboxPage),
          matching: find.text(_en.serversAddFirstTitle),
        ),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const ValueKey('add-first-server')));
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsOneWidget);
    });

    testWidgets('with no servers, the call to action takes the place of the '
        "Inbox's empty state, under the wordmark", (tester) async {
      await pumpSwitchloft(tester);
      await tester.pumpAndSettle();
      Finder inThreadArea(Finder finder) => find.descendant(
        of: find.byKey(const ValueKey('thread-area')),
        matching: finder,
      );
      expect(inThreadArea(find.byKey(const ValueKey('wordmark'))), findsOne);
      expect(inThreadArea(find.text(_en.serversAddFirstTitle)), findsOne);
      expect(find.text(_en.inboxEmptyTitle), findsNothing);
    });

    testWidgets('with a server, the Inbox keeps its own empty state', (
      tester,
    ) async {
      await pumpSwitchloft(tester, core: FakeCoreApi(servers: [fakeServer()]));
      await tester.pumpAndSettle();
      expect(find.text(_en.serversAddFirstTitle), findsNothing);
      expect(find.text(_en.inboxEmptyTitle), findsOneWidget);
    });

    testWidgets('when the core did not start, nothing offers to add one', (
      tester,
    ) async {
      final container = await pumpSwitchloft(
        tester,
        startError: const BridgeError(code: ErrorCode.store, message: 'x'),
      );
      await tester.pumpAndSettle();
      expect(find.text(_en.serversAddFirstTitle), findsNothing);
      container.read(routerProvider).go(AppDestination.servers.path);
      await tester.pumpAndSettle();
      expect(find.text(_en.serversAddFirstTitle), findsNothing);
      expect(find.byType(EmptyState), findsOneWidget);
    });

    testWidgets('the header has an Add server button when there are servers', (
      tester,
    ) async {
      await _pumpServers(tester, FakeCoreApi(servers: [fakeServer()]));
      await tester.tap(find.byKey(const ValueKey('servers-add')));
      await tester.pumpAndSettle();
      expect(find.byType(AddServerDialog), findsOneWidget);
    });
  });

  group("the rail's dots (R9)", () {
    Finder dot(String id) => find.byKey(ValueKey('rail-dot-$id'));

    testWidgets('one dot per server, by its connection, on every screen', (
      tester,
    ) async {
      final core = FakeCoreApi(
        servers: [
          fakeServer(),
          fakeServer(
            id: 'server-2',
            name: 'Home',
            connection: const ConnectionDto.keyMissing(),
          ),
        ],
      );
      final container = await pumpSwitchloft(tester, core: core);
      final rail = find.byKey(const ValueKey('rail'));
      for (final destination in AppDestination.values) {
        container.read(routerProvider).go(destination.path);
        await tester.pumpAndSettle();
        expect(
          find.descendant(of: rail, matching: find.byType(ConnectionDot)),
          findsNWidgets(2),
          reason: destination.name,
        );
      }
      Tone tone(String id) => tester
          .widget<ConnectionDot>(
            find.descendant(of: dot(id), matching: find.byType(ConnectionDot)),
          )
          .tone;
      expect(tone('server-1'), Tone.ok);
      expect(tone('server-2'), Tone.crit);
      expect(
        find.descendant(
          of: dot('server-2'),
          matching: find.byTooltip(
            _en.serversRailDotTooltip('Home', _en.serversConnectionKeyMissing),
          ),
        ),
        findsOneWidget,
      );

      core.push([
        UiEvent.serverChanged(fakeServer(id: 'server-3', name: 'Lab')),
      ]);
      await tester.pump();
      expect(dot('server-3'), findsOneWidget);
    });

    testWidgets('no dot without servers', (tester) async {
      await pumpSwitchloft(tester);
      expect(find.byType(ConnectionDot), findsNothing);
    });
  });
}

const _material = DefaultMaterialLocalizations();
