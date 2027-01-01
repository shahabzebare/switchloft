// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'servers.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The servers (`serversProvider`): the core's list, then every
/// `ServerChanged` the [UiEventDispatcher] routes here. It never lists them
/// again. Adding, changing and removing a server go through it, so that
/// what the core returns lands here too.

@ProviderFor(ServersNotifier)
final serversProvider = ServersNotifierProvider._();

/// The servers (`serversProvider`): the core's list, then every
/// `ServerChanged` the [UiEventDispatcher] routes here. It never lists them
/// again. Adding, changing and removing a server go through it, so that
/// what the core returns lands here too.
final class ServersNotifierProvider
    extends $NotifierProvider<ServersNotifier, ServersState> {
  /// The servers (`serversProvider`): the core's list, then every
  /// `ServerChanged` the [UiEventDispatcher] routes here. It never lists them
  /// again. Adding, changing and removing a server go through it, so that
  /// what the core returns lands here too.
  ServersNotifierProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'serversProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$serversNotifierHash();

  @$internal
  @override
  ServersNotifier create() => ServersNotifier();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(ServersState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<ServersState>(value),
    );
  }
}

String _$serversNotifierHash() => r'733d2f2e61462edbdaa4efdac4c16dd95ed8e7a1';

/// The servers (`serversProvider`): the core's list, then every
/// `ServerChanged` the [UiEventDispatcher] routes here. It never lists them
/// again. Adding, changing and removing a server go through it, so that
/// what the core returns lands here too.

abstract class _$ServersNotifier extends $Notifier<ServersState> {
  ServersState build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<ServersState, ServersState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<ServersState, ServersState>,
              ServersState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}
