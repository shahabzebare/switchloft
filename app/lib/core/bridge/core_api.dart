/// The Rust core as Dart sees it (spec M1-16, R8; plan §4.10).
///
/// Everything in the app talks to a [CoreApi]. The app uses [RustCoreApi];
/// tests use `FakeCoreApi`, so they need no Rust library.
library;

import '../../src/rust/api/caps.dart' as rust;
import '../../src/rust/api/lifecycle.dart' as rust;
import '../../src/rust/api/servers.dart' as rust;
import '../../src/rust/api/sessions.dart' as rust;
import '../../src/rust/api/settings.dart' as rust;
import '../../src/rust/dto.dart';
import '../../src/rust/frb_generated.dart';

export '../../src/rust/dto.dart';

/// What the core can do. Every call throws a [BridgeError] when it fails.
///
/// Call [init] first. Then listen to [uiEvents], and only after that ask for
/// the lists: a change in between comes as an event.
abstract class CoreApi {
  /// Starts the core. Calling it again, as a hot restart does, starts nothing
  /// and returns the same [AppInfo].
  Future<AppInfo> init(InitConfig config);

  /// Everything that changes, in batches. A new call ends the stream before.
  Stream<UiEventBatch> uiEvents();

  /// Says whether the window is on screen, and which chat the user looks at.
  /// A hidden window gets fewer batches.
  Future<void> setWindowState({required bool visible, ChatRef? focusedChat});

  /// Adds a server. Its steps come as [UiEvent_ProbeProgress].
  Future<ServerDto> addServer(AddServerInput input);

  /// Changes a server's name, URL or key.
  Future<ServerDto> updateServer(String id, ServerPatchInput patch);

  /// Removes a server. No event says that it is gone: drop it when this
  /// returns.
  Future<void> removeServer(String id);

  /// Every server, oldest first.
  Future<List<ServerDto>> listServers();

  /// The sessions of one server, or of all of them.
  Future<List<SessionDto>> listSessions({String? serverId});

  /// What can be done with a session.
  Future<CapsDto> capabilities(SessionRef session);

  /// Every setting that was stored.
  Future<List<SettingDto>> getSettings();

  /// Stores a setting. [valueJson] is JSON text.
  Future<void> setSetting(String key, String valueJson);
}

/// The real core, in the Rust library that ships with the app.
class RustCoreApi implements CoreApi {
  /// The library is loaded by [init].
  const RustCoreApi();

  @override
  Future<AppInfo> init(InitConfig config) => throw UnimplementedError();

  @override
  Stream<UiEventBatch> uiEvents() => throw UnimplementedError();

  @override
  Future<void> setWindowState({required bool visible, ChatRef? focusedChat}) =>
      throw UnimplementedError();

  @override
  Future<ServerDto> addServer(AddServerInput input) =>
      throw UnimplementedError();

  @override
  Future<ServerDto> updateServer(String id, ServerPatchInput patch) =>
      throw UnimplementedError();

  @override
  Future<void> removeServer(String id) => throw UnimplementedError();

  @override
  Future<List<ServerDto>> listServers() => throw UnimplementedError();

  @override
  Future<List<SessionDto>> listSessions({String? serverId}) =>
      throw UnimplementedError();

  @override
  Future<CapsDto> capabilities(SessionRef session) =>
      throw UnimplementedError();

  @override
  Future<List<SettingDto>> getSettings() => throw UnimplementedError();

  @override
  Future<void> setSetting(String key, String valueJson) =>
      throw UnimplementedError();
}
