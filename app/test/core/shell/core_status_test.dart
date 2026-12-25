// The shell's line about the core (from spec M1-16, AC6), now fed by the
// UiEventDispatcher (spec M1-17, R8), on a FakeCoreApi.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/core/shell/core_status.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/core/theme/tokens.dart';

import '../../support/switchloft_app.dart';

/// A core whose server changes while the app reads the list: the change comes
/// on the stream, and then the list, which is older.
class _ChangedWhileListed extends FakeCoreApi {
  _ChangedWhileListed() : super(servers: [fakeServer(name: 'Old')]);

  @override
  Future<List<ServerDto>> listServers() async {
    final listed = await super.listServers();
    push([UiEvent.serverChanged(fakeServer(name: 'New'))]);
    return listed;
  }
}

/// A core whose list of servers fails: since the inbox (M3-09) calls the
/// core too, `nextError` would reach whichever call comes first.
class _ServersFail extends FakeCoreApi {
  _ServersFail(this.error);

  final BridgeError error;

  @override
  Future<List<ServerDto>> listServers() async => throw error;
}

/// Counts the calls to [uiEvents]: a second one would end the first stream.
class _CountingCore extends FakeCoreApi {
  int streams = 0;

  @override
  Stream<UiEventBatch> uiEvents() {
    streams++;
    return super.uiEvents();
  }
}

void main() {
  String status(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const ValueKey('core-status'))).data ?? '';

  testWidgets('shows the stored servers and follows the events', (
    tester,
  ) async {
    final core = FakeCoreApi(servers: [fakeServer()]);
    await pumpSwitchloft(tester, core: core);
    expect(status(tester), 'Core ready · 1 server');

    core.push([
      UiEvent.serverChanged(fakeServer(name: 'Renamed')),
      UiEvent.serverChanged(fakeServer(id: 'server-2')),
      UiEvent.sessionUpsert(fakeSession()),
    ]);
    await tester.pump();
    expect(status(tester), 'Core ready · 2 servers');
  });

  testWidgets('a change that comes before the list wins over it', (
    tester,
  ) async {
    final container = await pumpSwitchloft(tester, core: _ChangedWhileListed());
    expect(status(tester), 'Core ready · 1 server');
    expect(container.read(coreStatusProvider).servers['server-1']?.name, 'New');
  });

  testWidgets('shows why the core did not start, and asks it nothing', (
    tester,
  ) async {
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    final core = _CountingCore()..nextError = error;
    await pumpSwitchloft(tester, core: core, startError: error);
    expect(status(tester), 'Core error: store (disk full)');
    expect(core.streams, 0);
    expect(core.nextError, error, reason: 'no call was made');
  });

  testWidgets('shows an error from a call or an event', (tester) async {
    const error = BridgeError(code: ErrorCode.keychain, message: 'locked');
    final core = _ServersFail(error);
    await pumpSwitchloft(tester, core: core);
    expect(status(tester), 'Core error: keychain (locked)');

    core.push([
      const UiEvent.error(
        BridgeError(code: ErrorCode.store, message: 'disk full'),
      ),
    ]);
    await tester.pump();
    expect(status(tester), 'Core error: store (disk full)');
  });

  testWidgets('an error shows in the crit color', (tester) async {
    await pumpSwitchloft(
      tester,
      startError: const BridgeError(code: ErrorCode.store, message: 'x'),
    );
    final text = tester.widget<Text>(find.byKey(const ValueKey('core-status')));
    expect(text.style?.color, SwitchloftColors.light.crit);
    expect(text.style?.fontFamily, SwitchloftFonts.mono);
  });

  testWidgets('the app listens to the core once, through the dispatcher '
      '(R8)', (tester) async {
    final core = _CountingCore();
    await pumpSwitchloft(tester, core: core);
    expect(core.streams, 1);
    core.push([UiEvent.serverChanged(fakeServer())]);
    await tester.pump();
    expect(status(tester), 'Core ready · 1 server');
  });

  testWidgets('it sits in the shell, on every screen', (tester) async {
    final container = await pumpSwitchloft(tester);
    for (final destination in AppDestination.values) {
      container.read(routerProvider).go(destination.path);
      await tester.pumpAndSettle();
      expect(
        find.descendant(
          of: find.byType(AppShell),
          matching: find.byKey(const ValueKey('core-status')),
        ),
        findsOneWidget,
        reason: destination.name,
      );
    }
  });

  testWidgets('stops listening when it goes away', (tester) async {
    final core = FakeCoreApi();
    await pumpSwitchloft(tester, core: core);
    await tester.pumpWidget(const SizedBox());
    core.push([UiEvent.serverChanged(fakeServer())]);
    await tester.pump();
    expect(tester.takeException(), isNull, reason: 'nothing listens any more');
  });
}
