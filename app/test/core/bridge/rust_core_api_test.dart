// RustCoreApi calls the generated function with the same arguments (spec
// M1-16, R8). A mock stands in for the Rust library; the real one runs in
// integration_test/core_bridge_test.dart.
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/src/rust/frb_generated.dart';

/// Writes each call down, and answers with something of the right type.
class RecordingApi implements RustLibApi {
  final List<(Symbol, Map<Symbol, Object?>)> calls = [];

  final Map<Symbol, Object?> answers = {
    #crateApiLifecycleInit: Future.value(FakeCoreApi().appInfo),
    #crateApiLifecycleUiEvents: const Stream<UiEventBatch>.empty(),
    #crateApiServersAddServer: Future.value(fakeServer()),
    #crateApiServersUpdateServer: Future.value(fakeServer()),
    #crateApiServersListServers: Future.value([fakeServer()]),
    #crateApiSessionsListSessions: Future.value([fakeSession()]),
    #crateApiCapsCapabilities: Future.value(const CapsDto(capabilities: [])),
    #crateApiSettingsGetSettings: Future.value(<SettingDto>[]),
  };

  @override
  Object? noSuchMethod(Invocation invocation) {
    calls.add((invocation.memberName, {...invocation.namedArguments}));
    return answers[invocation.memberName] ?? Future<void>.value();
  }
}

void main() {
  test('each method calls its own function with its arguments', () async {
    final api = RecordingApi();
    RustLib.initMock(api: api);
    addTearDown(RustLib.dispose);
    const CoreApi core = RustCoreApi();
    const config = InitConfig(
      appDataDir: '/data',
      cacheDir: '/cache',
      logsDir: '/logs',
      locale: 'en',
      platform: 'macos',
    );
    const chat = ChatRef(serverId: 'a', session: 'b', chatId: 'c@c.us');
    const input = AddServerInput(requestId: 'r', baseUrl: 'u', apiKey: 'k');
    const patch = ServerPatchInput(name: 'x');
    const session = SessionRef(serverId: 'a', name: 'b');

    await core.init(config);
    await core.uiEvents().toList();
    await core.setWindowState(visible: false, focusedChat: chat);
    await core.setWindowFocus(false);
    await core.noteUserInput();
    await core.addServer(input);
    await core.updateServer('a', patch);
    await core.removeServer('a');
    await core.listServers();
    await core.listSessions(serverId: 'a');
    await core.capabilities(session);
    await core.getSettings();
    await core.setSetting('language', '"ar"');

    expect(api.calls.map((call) => call.$1), [
      #crateApiLifecycleInit,
      #crateApiLifecycleUiEvents,
      #crateApiLifecycleSetWindowState,
      #crateApiWindowSetWindowFocus,
      #crateApiWindowNoteUserInput,
      #crateApiServersAddServer,
      #crateApiServersUpdateServer,
      #crateApiServersRemoveServer,
      #crateApiServersListServers,
      #crateApiSessionsListSessions,
      #crateApiCapsCapabilities,
      #crateApiSettingsGetSettings,
      #crateApiSettingsSetSetting,
    ]);
    expect(api.calls.map((call) => call.$2), [
      {#cfg: config},
      isEmpty,
      {#visible: false, #focusedChat: chat},
      {#focused: false},
      isEmpty,
      {#input: input},
      {#id: 'a', #patch: patch},
      {#id: 'a'},
      isEmpty,
      {#filter: const SessionFilter(serverId: 'a')},
      {#s: session},
      isEmpty,
      {#key: 'language', #valueJson: '"ar"'},
    ]);
  });
}
