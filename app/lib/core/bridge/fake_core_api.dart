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

  /// What the next call throws, once, but for [setWindowFocus] and
  /// [noteUserInput]: the app makes those on every click, which would use it
  /// up before the call a test is about.
  BridgeError? nextError;

  /// What the next [setWindowFocus] or [noteUserInput] throws, once.
  BridgeError? nextWindowError;

  /// What [setWindowState] was told, in order.
  final List<({bool visible, ChatRef? focusedChat})> windowStates = [];

  /// What [setWindowFocus] was told, in order.
  final List<bool> windowFocus = [];

  /// How many times [noteUserInput] was called.
  int userInputs = 0;

  /// Replaces what [addServer] does, for example to push its steps first.
  Future<ServerDto> Function(AddServerInput input)? onAddServer;

  /// The stream of the last [uiEvents] call. It keeps what is pushed until
  /// somebody listens, and from then on delivers it at once: one `pump` after
  /// a [push] shows what it did.
  StreamController<UiEventBatch> _events = StreamController(sync: true);
  bool _isTaken = false;

  /// Sends a batch to whoever listens. Before anybody does, it waits.
  void push(List<UiEvent> events) => _events.add(UiEventBatch(events: events));

  void _failOnce() {
    final error = nextError;
    nextError = null;
    if (error != null) throw error;
  }

  @override
  Future<AppInfo> init(InitConfig config) async {
    _failOnce();
    return appInfo;
  }

  @override
  Stream<UiEventBatch> uiEvents() {
    if (_isTaken) {
      unawaited(_events.close());
      _events = StreamController(sync: true);
    }
    _isTaken = true;
    return _events.stream;
  }

  @override
  Future<void> setWindowState({
    required bool visible,
    ChatRef? focusedChat,
  }) async {
    _failOnce();
    windowStates.add((visible: visible, focusedChat: focusedChat));
  }

  void _failWindowOnce() {
    final error = nextWindowError;
    nextWindowError = null;
    if (error != null) throw error;
  }

  @override
  Future<void> setWindowFocus(bool focused) async {
    _failWindowOnce();
    windowFocus.add(focused);
  }

  @override
  Future<void> noteUserInput() async {
    _failWindowOnce();
    userInputs++;
  }

  @override
  Future<ServerDto> addServer(AddServerInput input) async {
    _failOnce();
    final onAddServer = this.onAddServer;
    if (onAddServer != null) return onAddServer(input);
    final added = fakeServer(
      id: 'added-${++_added}',
      name: input.name ?? Uri.parse(input.baseUrl).host,
      baseUrl: input.baseUrl,
      sessionCount: 0,
    );
    servers.add(added);
    return added;
  }

  int _added = 0;

  @override
  Future<ServerDto> updateServer(String id, ServerPatchInput patch) async {
    _failOnce();
    final index = servers.indexWhere((server) => server.id == id);
    if (index < 0) {
      throw const BridgeError(
        code: ErrorCode.notFound,
        message: 'no such server',
      );
    }
    final old = servers[index];
    return servers[index] = ServerDto(
      id: old.id,
      name: patch.name ?? old.name,
      baseUrl: patch.baseUrl ?? old.baseUrl,
      engine: old.engine,
      version: old.version,
      tier: old.tier,
      workerId: old.workerId,
      keyScope: old.keyScope,
      connection: old.connection,
      insecureHttp: old.insecureHttp,
      sessionCount: old.sessionCount,
      lastSeenAt: old.lastSeenAt,
    );
  }

  @override
  Future<void> removeServer(String id) async {
    _failOnce();
    servers.removeWhere((server) => server.id == id);
    sessions.removeWhere((session) => session.serverId == id);
  }

  @override
  Future<List<ServerDto>> listServers() async {
    _failOnce();
    return [...servers];
  }

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) async {
    _failOnce();
    return [
      for (final session in sessions)
        if (serverId == null || session.serverId == serverId) session,
    ];
  }

  @override
  Future<CapsDto> capabilities(SessionRef session) async {
    _failOnce();
    return caps;
  }

  @override
  Future<List<SettingDto>> getSettings() async {
    _failOnce();
    return [
      for (final MapEntry(:key, :value) in settings.entries)
        SettingDto(name: key, valueJson: value),
    ];
  }

  @override
  Future<void> setSetting(String key, String valueJson) async {
    _failOnce();
    settings[key] = valueJson;
  }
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

/// A session for a test: it works, and has nothing unread.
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
  unreadChats: 0,
  unreadMessages: 0,
  unreadMentions: 0,
);
