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
    #crateApiThreadMessages: Future.value(const MessagePage(items: [])),
    #crateApiThreadMessagesAround: Future.value(const MessagePage(items: [])),
    #crateApiThreadMessageAtOrAfter: Future<MsgRef?>.value(),
    #crateApiThreadMessageRows: Future.value(<MessageDto>[]),
    #crateApiDiagnosticsDiagnosticsReport: Future.value('report'),
    #crateApiDiagnosticsLogsDir: Future.value('/logs'),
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

  test("the thread's calls reach their functions, the row ids as the "
      "bridge's list of 64-bit ints (spec M3-10)", () async {
    final api = RecordingApi();
    RustLib.initMock(api: api);
    addTearDown(RustLib.dispose);
    const CoreApi core = RustCoreApi();
    const chat = ChatRef(serverId: 'a', session: 'b', chatId: 'c@c.us');
    const cursor = Cursor(value: 'm3:x');
    const msg = MsgRef(serverId: 'a', session: 'b', msgId: 'false_c@c.us_X');

    await core.messages(chat, cursor: cursor, dir: Direction.newer, limit: 50);
    await core.messagesAround(chat, msg, radius: 25);
    await core.messageAtOrAfter(chat, 1767139200);
    await core.messageRows(chat, [3, 1]);

    expect(api.calls.map((call) => call.$1), [
      #crateApiThreadMessages,
      #crateApiThreadMessagesAround,
      #crateApiThreadMessageAtOrAfter,
      #crateApiThreadMessageRows,
    ]);
    expect(api.calls[0].$2, {
      #chat: chat,
      #cursor: cursor,
      #dir: Direction.newer,
      #limit: 50,
    });
    expect(api.calls[1].$2, {#chat: chat, #msg: msg, #radius: 25});
    expect(api.calls[2].$2, {#chat: chat, #ts: 1767139200});
    final rows = api.calls[3].$2;
    expect(rows[#chat], chat);
    expect(
      [for (final pk in rows[#pks]! as List) (pk as BigInt).toInt()],
      [3, 1],
    );
  });

  test('the diagnostics calls reach their functions (spec M5-05)', () async {
    final api = RecordingApi();
    RustLib.initMock(api: api);
    addTearDown(RustLib.dispose);
    const CoreApi core = RustCoreApi();
    const app = DiagnosticsAppDto(
      flutterVersion: '3.50.1',
      dartVersion: '3.14.0',
      os: 'macos',
      osVersion: '15.2',
      cpuArch: 'arm64',
      uiLanguage: 'ar',
      uiDirection: 'rtl',
    );

    expect(
      await core.diagnosticsReport(includeNames: true, app: app),
      'report',
    );
    expect(await core.logsDir(), '/logs');
    expect(api.calls.map((call) => call.$1), [
      #crateApiDiagnosticsDiagnosticsReport,
      #crateApiDiagnosticsLogsDir,
    ]);
    expect(api.calls.map((call) => call.$2), [
      {#includeNames: true, #app: app},
      isEmpty,
    ]);
  });
}
