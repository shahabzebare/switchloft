import 'dart:async';

import 'core_api.dart';

/// A [CoreApi] for tests (spec M1-16, R8). It returns what the test puts in,
/// and [push] sends events as the core would.
///
/// The real app never uses it, so a release build leaves it out.
class FakeCoreApi implements CoreApi {
  /// A core with these servers, sessions and settings (JSON text by key).
  FakeCoreApi({
    List<ServerDto> servers = const [],
    List<SessionDto> sessions = const [],
    Map<String, String> settings = const {},
    this.caps = const CapsDto(capabilities: []),
    this.appInfo = const AppInfo(
      appVersion: '0.0.0',
      coreVersion: '0.0.0',
      schemaVersion: 1,
    ),
  }) : servers = [...servers],
       sessions = [...sessions],
       settings = {...settings};

  /// What [listServers] returns. The calls that change servers change it.
  final List<ServerDto> servers;

  /// What [listSessions] returns.
  final List<SessionDto> sessions;

  /// What [getSettings] returns and [setSetting] changes, as JSON text.
  final Map<String, String> settings;

  /// What [capabilities] returns.
  CapsDto caps;

  /// What [init] returns.
  final AppInfo appInfo;

  /// What the next call throws, once.
  BridgeError? nextError;

  /// What [setWindowState] was told, in order.
  final List<({bool visible, ChatRef? focusedChat})> windowStates = [];

  /// Replaces what [addServer] does, for example to push its steps first.
  Future<ServerDto> Function(AddServerInput input)? onAddServer;

  /// Sends a batch to whoever listens. Before anybody does, it waits.
  void push(List<UiEvent> events) {}

  @override
  Future<AppInfo> init(InitConfig config) async => appInfo;

  @override
  Stream<UiEventBatch> uiEvents() => const Stream.empty();

  @override
  Future<void> setWindowState({
    required bool visible,
    ChatRef? focusedChat,
  }) async {}

  @override
  Future<ServerDto> addServer(AddServerInput input) async => fakeServer();

  @override
  Future<ServerDto> updateServer(String id, ServerPatchInput patch) async =>
      fakeServer();

  @override
  Future<void> removeServer(String id) async {}

  @override
  Future<List<ServerDto>> listServers() async => [];

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) async => [];

  @override
  Future<CapsDto> capabilities(SessionRef session) async => caps;

  @override
  Future<List<SettingDto>> getSettings() async => [];

  @override
  Future<void> setSetting(String key, String valueJson) async {}
}

/// A server for a test: connected, with one session.
ServerDto fakeServer({
  String id = 'server-1',
  String name = 'Office',
  String baseUrl = 'https://waha.example.com',
  EngineDto engine = EngineDto.gows,
  String? version = '2026.10.1',
  ConnectionDto connection = const ConnectionDto.connected(),
  bool insecureHttp = false,
  int sessionCount = 1,
}) => ServerDto(
  id: id,
  name: name,
  baseUrl: baseUrl,
  engine: engine,
  version: version,
  tier: TierDto.core,
  keyScope: const KeyScopeDto.admin(),
  connection: connection,
  insecureHttp: insecureHttp,
  sessionCount: sessionCount,
);

/// A session for a test: it works.
SessionDto fakeSession({
  String serverId = 'server-1',
  String name = 'default',
  SessionStatusDto status = const SessionStatusDto.working(),
  StatusDataDto statusData = const StatusDataDto.none(),
  int? color = 0,
}) => SessionDto(
  serverId: serverId,
  name: name,
  status: status,
  statusData: statusData,
  color: color,
);
