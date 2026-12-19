import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';

part 'sessions.g.dart';

/// Stub (red).
@immutable
final class SessionsState {
  /// Stub.
  const SessionsState({
    this.names = const [],
    this.byName = const {},
    this.isLoaded = false,
    this.error,
  });

  /// Stub.
  final List<String> names;

  /// Stub.
  final Map<String, SessionDto> byName;

  /// Stub.
  final bool isLoaded;

  /// Stub.
  final BridgeError? error;
}

/// Stub (red).
@riverpod
class SessionsByServerNotifier extends _$SessionsByServerNotifier {
  @override
  SessionsState build(String serverId) => const SessionsState();
}
