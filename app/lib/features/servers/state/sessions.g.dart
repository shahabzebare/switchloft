// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'sessions.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// Stub (red).

@ProviderFor(SessionsByServerNotifier)
final sessionsByServerProvider = SessionsByServerNotifierFamily._();

/// Stub (red).
final class SessionsByServerNotifierProvider
    extends $NotifierProvider<SessionsByServerNotifier, SessionsState> {
  /// Stub (red).
  SessionsByServerNotifierProvider._({
    required SessionsByServerNotifierFamily super.from,
    required String super.argument,
  }) : super(
         retry: null,
         name: r'sessionsByServerProvider',
         isAutoDispose: true,
         dependencies: null,
         $allTransitiveDependencies: null,
       );

  @override
  String debugGetCreateSourceHash() => _$sessionsByServerNotifierHash();

  @override
  String toString() {
    return r'sessionsByServerProvider'
        ''
        '($argument)';
  }

  @$internal
  @override
  SessionsByServerNotifier create() => SessionsByServerNotifier();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(SessionsState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<SessionsState>(value),
    );
  }

  @override
  bool operator ==(Object other) {
    return other is SessionsByServerNotifierProvider &&
        other.argument == argument;
  }

  @override
  int get hashCode {
    return argument.hashCode;
  }
}

String _$sessionsByServerNotifierHash() =>
    r'ccd1b5f4952636b50dd0002d34d041445c537598';

/// Stub (red).

final class SessionsByServerNotifierFamily extends $Family
    with
        $ClassFamilyOverride<
          SessionsByServerNotifier,
          SessionsState,
          SessionsState,
          SessionsState,
          String
        > {
  SessionsByServerNotifierFamily._()
    : super(
        retry: null,
        name: r'sessionsByServerProvider',
        dependencies: null,
        $allTransitiveDependencies: null,
        isAutoDispose: true,
      );

  /// Stub (red).

  SessionsByServerNotifierProvider call(String serverId) =>
      SessionsByServerNotifierProvider._(argument: serverId, from: this);

  @override
  String toString() => r'sessionsByServerProvider';
}

/// Stub (red).

abstract class _$SessionsByServerNotifier extends $Notifier<SessionsState> {
  late final _$args = ref.$arg as String;
  String get serverId => _$args;

  SessionsState build(String serverId);
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<SessionsState, SessionsState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<SessionsState, SessionsState>,
              SessionsState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, () => build(_$args));
  }
}
