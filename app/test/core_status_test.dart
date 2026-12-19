// The placeholder's line about the core, on a FakeCoreApi (spec M1-16, AC6).
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';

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

void main() {
  String status(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const ValueKey('core-status'))).data ?? '';

  testWidgets('shows the stored servers and follows the events', (
    tester,
  ) async {
    final core = FakeCoreApi(servers: [fakeServer()]);
    await tester.pumpWidget(SwitchloftApp(core: core));
    await tester.pump();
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
    await tester.pumpWidget(SwitchloftApp(core: _ChangedWhileListed()));
    await tester.pump();
    expect(status(tester), 'Core ready · 1 server');
    final state = tester.state<CoreStatusState>(find.byType(CoreStatus));
    expect(state.servers['server-1']?.name, 'New');
  });

  testWidgets('shows why the core did not start', (tester) async {
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    await tester.pumpWidget(
      SwitchloftApp(core: FakeCoreApi(), startError: error),
    );
    await tester.pump();
    expect(status(tester), 'Core error: store (disk full)');
  });

  testWidgets('shows an error from a call, the stream or an event', (
    tester,
  ) async {
    const error = BridgeError(code: ErrorCode.keychain, message: 'locked');
    final core = FakeCoreApi()..nextError = error;
    await tester.pumpWidget(SwitchloftApp(core: core));
    await tester.pump();
    expect(status(tester), 'Core error: keychain (locked)');

    core.push([
      const UiEvent.error(
        BridgeError(code: ErrorCode.store, message: 'disk full'),
      ),
    ]);
    await tester.pump();
    expect(status(tester), 'Core error: store (disk full)');
  });

  testWidgets('stops listening when it goes away', (tester) async {
    final core = FakeCoreApi();
    await tester.pumpWidget(SwitchloftApp(core: core));
    await tester.pumpWidget(const SizedBox());
    core.push([UiEvent.serverChanged(fakeServer())]);
    await tester.pump();
    expect(tester.takeException(), isNull, reason: 'nothing listens any more');
  });
}
