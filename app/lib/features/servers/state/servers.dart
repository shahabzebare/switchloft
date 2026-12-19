import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'servers.g.dart';

/// Stub (red).
@immutable
final class ServersState {
  /// Stub.
  const ServersState({
    this.ids = const [],
    this.byId = const {},
    this.isLoaded = false,
    this.error,
  });

  /// Stub.
  final List<String> ids;

  /// Stub.
  final Map<String, ServerDto> byId;

  /// Stub.
  final bool isLoaded;

  /// Stub.
  final BridgeError? error;
}

/// Stub (red).
@Riverpod(keepAlive: true)
class ServersNotifier extends _$ServersNotifier {
  @override
  ServersState build() => const ServersState();

  /// Stub.
  Future<ServerDto> add(AddServerInput input) =>
      ref.read(coreApiProvider).addServer(input);

  /// Stub.
  Future<ServerDto> update(String id, ServerPatchInput patch) =>
      ref.read(coreApiProvider).updateServer(id, patch);

  /// Stub.
  Future<void> remove(String id) => ref.read(coreApiProvider).removeServer(id);
}
