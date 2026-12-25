import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../../../core/events/ui_event_dispatcher.dart';

part 'servers.g.dart';

/// The servers the app knows (spec M1-20, design notes): their ids in order,
/// oldest first, and each one's DTO. Rust has the servers; this is the view
/// of them.
@immutable
final class ServersState {
  /// A state.
  const ServersState({
    this.ids = const [],
    this.byId = const {},
    this.isLoaded = false,
    this.error,
  });

  /// The servers' ids, oldest first. The same list until a server comes or
  /// goes, so a list that shows them rebuilds only then.
  final List<String> ids;

  /// Each server, by id.
  final Map<String, ServerDto> byId;

  /// Whether the core has listed them.
  final bool isLoaded;

  /// Why they couldn't be listed.
  final BridgeError? error;

  /// With [server] put in: a new one goes last, a known one keeps its place.
  ServersState _put(ServerDto server) => ServersState(
    ids: byId.containsKey(server.id) ? ids : [...ids, server.id],
    byId: {...byId, server.id: server},
    isLoaded: isLoaded,
    error: error,
  );

  /// Without the server [id].
  ServersState _without(String id) => ServersState(
    ids: [
      for (final known in ids)
        if (known != id) known,
    ],
    byId: {...byId}..remove(id),
    isLoaded: isLoaded,
    error: error,
  );
}

/// The servers (`serversProvider`): the core's list, then every
/// `ServerChanged` the [UiEventDispatcher] routes here. It never lists them
/// again. Adding, changing and removing a server go through it, so that
/// what the core returns lands here too.
@Riverpod(keepAlive: true)
class ServersNotifier extends _$ServersNotifier {
  /// Servers removed in this run. Ids are never used again, so nothing
  /// brings them back.
  final Set<String> _removed = {};

  /// How many `ServerChanged` events came for each server: a call's result
  /// is older than an event that came while it ran.
  final Map<String, int> _changes = {};

  @override
  ServersState build() {
    if (ref.watch(coreStartErrorProvider) != null) return const ServersState();
    // Listen first: a change while the list is read comes as an event.
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listener = dispatcher.listen(
      const UiEventKey(UiEventType.server),
      _onServerChanged,
    );
    ref.onDispose(listener.dispose);
    unawaited(_load(ref.watch(coreApiProvider)));
    return const ServersState();
  }

  Future<void> _load(CoreApi core) async {
    try {
      final listed = await core.listServers();
      if (!ref.mounted) return;
      // An event that came first is newer than the list: it wins, and keeps
      // its place after the listed servers.
      final early = state;
      var next = const ServersState(isLoaded: true);
      for (final server in listed) {
        if (_removed.contains(server.id)) continue;
        next = next._put(early.byId[server.id] ?? server);
      }
      for (final id in early.ids) {
        next = next._put(early.byId[id]!);
      }
      state = next;
    } on BridgeError catch (error) {
      if (ref.mounted) {
        state = ServersState(ids: state.ids, byId: state.byId, error: error);
      }
    }
  }

  void _onServerChanged(UiEvent event) {
    if (event case UiEvent_ServerChanged(field0: final server)) {
      if (_removed.contains(server.id)) return;
      _changes.update(server.id, (n) => n + 1, ifAbsent: () => 1);
      state = state._put(server);
    }
  }

  /// Puts what a call returned, unless an event about the server came while
  /// the call ran: that one is newer.
  void _putResult(ServerDto server, int changesBefore) {
    if (!ref.mounted || _removed.contains(server.id)) return;
    if ((_changes[server.id] ?? 0) != changesBefore) return;
    state = state._put(server);
  }

  /// Adds a server (`add_server`). Its steps come as `ProbeProgress` events
  /// with the input's request id.
  ///
  /// Throws the core's [BridgeError] when it fails; nothing is added then.
  Future<ServerDto> add(AddServerInput input) async {
    final server = await ref.read(coreApiProvider).addServer(input);
    // Its id is new: any event about it came while the call ran.
    _putResult(server, 0);
    return server;
  }

  /// Renames a server, moves it to a new URL or gives it a new key
  /// (`update_server`).
  ///
  /// Throws the core's [BridgeError] when it fails; nothing changed then.
  Future<ServerDto> update(String id, ServerPatchInput patch) async {
    final before = _changes[id] ?? 0;
    final server = await ref.read(coreApiProvider).updateServer(id, patch);
    _putResult(server, before);
    return server;
  }

  /// Removes a server, its stored key and its cached data from this device
  /// (`remove_server`). No event says that it is gone: it goes when this
  /// returns.
  ///
  /// Throws the core's [BridgeError] when it fails; the server stays then.
  Future<void> remove(String id) async {
    await ref.read(coreApiProvider).removeServer(id);
    if (!ref.mounted) return;
    _removed.add(id);
    state = state._without(id);
  }
}
