// What other tests rely on when they use FakeCoreApi (spec M1-16, R8).
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';

const config = InitConfig(
  appDataDir: '/data',
  cacheDir: '/cache',
  logsDir: '/logs',
  locale: 'en',
  platform: 'macos',
);

AddServerInput add({String? name}) => AddServerInput(
  requestId: 'req-1',
  name: name,
  baseUrl: 'https://new.example.com',
  apiKey: 'key',
);

void main() {
  test('returns the DTOs it was given', () async {
    final other = fakeSession(serverId: 'server-2');
    const caps = CapsDto(
      capabilities: [
        CapabilityDto(action: ActionDto.merge, support: SupportDto.yes()),
      ],
    );
    final CoreApi core = FakeCoreApi(
      servers: [fakeServer()],
      sessions: [fakeSession(), other],
      settings: {'language': '"ar"'},
      caps: caps,
    );
    expect(await core.init(config), await core.init(config));
    expect(await core.listServers(), [fakeServer()]);
    expect(await core.listSessions(), [fakeSession(), other]);
    expect(await core.listSessions(serverId: 'server-2'), [other]);
    expect(
      await core.capabilities(
        const SessionRef(serverId: 'server-1', name: 'default'),
      ),
      caps,
    );
    expect(await core.getSettings(), [
      const SettingDto(name: 'language', valueJson: '"ar"'),
    ]);
  });

  test('its calls change what it returns', () async {
    final core = FakeCoreApi(
      servers: [fakeServer()],
      sessions: [fakeSession()],
    );
    final added = await core.addServer(add());
    expect(added.name, 'new.example.com');
    expect(added.baseUrl, 'https://new.example.com');
    final renamed = await core.updateServer(
      added.id,
      const ServerPatchInput(name: 'Home'),
    );
    expect((renamed.id, renamed.name), (added.id, 'Home'));
    expect(await core.listServers(), [fakeServer(), renamed]);

    await core.removeServer('server-1');
    expect(await core.listServers(), [renamed]);
    expect(await core.listSessions(), isEmpty);

    await core.setSetting('appearance.theme', '"dark"');
    expect(core.settings, {'appearance.theme': '"dark"'});
    const chat = ChatRef(serverId: 'a', session: 'b', chatId: 'c@c.us');
    await core.setWindowState(visible: false, focusedChat: chat);
    expect(core.windowStates, [(visible: false, focusedChat: chat)]);
    await core.setWindowFocus(false);
    await core.setWindowFocus(true);
    expect(core.windowFocus, [false, true]);
    await core.noteUserInput();
    expect(core.userInputs, 1);
  });

  test('the window calls have their own next error, so input from a click '
      "doesn't use up the one a test is about", () async {
    final core = FakeCoreApi();
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    core.nextError = error;
    await core.noteUserInput();
    await core.setWindowFocus(true);
    expect(core.userInputs, 1);
    expect(core.windowFocus, [true]);
    await expectLater(core.getSettings(), throwsA(error));

    for (final call in <Future<void> Function()>[
      () => core.setWindowFocus(false),
      core.noteUserInput,
    ]) {
      core.nextWindowError = error;
      await expectLater(call(), throwsA(error));
    }
    expect(core.userInputs, 1);
    expect(core.windowFocus, [true]);
  });

  test('throws the next error once', () async {
    final core = FakeCoreApi();
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    final calls = <Future<Object?> Function()>[
      () => core.init(config),
      () => core.setWindowState(visible: true),
      () => core.addServer(add()),
      () => core.updateServer('a', const ServerPatchInput()),
      () => core.removeServer('a'),
      core.listServers,
      core.listSessions,
      () => core.capabilities(const SessionRef(serverId: 'a', name: 'b')),
      core.getSettings,
      () => core.setSetting('language', '"ar"'),
    ];
    for (final call in calls) {
      core.nextError = error;
      await expectLater(call(), throwsA(error));
    }
    expect(core.settings, isEmpty);
    expect(await core.listServers(), isEmpty);
    await expectLater(
      core.updateServer('gone', const ServerPatchInput(name: 'x')),
      throwsA(
        isA<BridgeError>().having((e) => e.code, 'code', ErrorCode.notFound),
      ),
    );
  });

  test('pushes scripted batches while a server is added', () async {
    final core = FakeCoreApi();
    UiEvent step(ProbeStepDto step, ProbeStateDto state) =>
        UiEvent.probeProgress(requestId: 'req-1', step: step, state: state);
    core.onAddServer = (input) async {
      core
        ..push([step(ProbeStepDto.ping, ProbeStateDto.running)])
        ..push([step(ProbeStepDto.ping, ProbeStateDto.failed)]);
      throw const BridgeError(code: ErrorCode.notWaha, message: 'no');
    };
    final seen = <UiEvent>[];
    final listening = core.uiEvents().listen(
      (batch) => seen.addAll(batch.events),
    );
    await expectLater(core.addServer(add()), throwsA(isA<BridgeError>()));
    await pumpEventQueue();
    expect(seen, [
      step(ProbeStepDto.ping, ProbeStateDto.running),
      step(ProbeStepDto.ping, ProbeStateDto.failed),
    ]);
    await listening.cancel();
  });

  test('keeps batches until somebody listens, and has one listener', () async {
    final core = FakeCoreApi()..push([UiEvent.serverChanged(fakeServer())]);
    final first = core.uiEvents();
    final firstBatches = first.toList();
    await pumpEventQueue();
    final second = <UiEventBatch>[];
    final listening = core.uiEvents().listen(second.add);
    expect((await firstBatches).length, 1, reason: 'the old stream ends');
    core.push([UiEvent.sessionUpsert(fakeSession())]);
    await pumpEventQueue();
    expect(second.single.events, [UiEvent.sessionUpsert(fakeSession())]);
    await listening.cancel();
  });
}
