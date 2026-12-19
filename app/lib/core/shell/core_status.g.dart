// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'core_status.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The core's status (`coreStatusProvider`): its first list of servers, then
/// the server and error events that the [UiEventDispatcher] routes to it.

@ProviderFor(CoreStatusNotifier)
final coreStatusProvider = CoreStatusNotifierProvider._();

/// The core's status (`coreStatusProvider`): its first list of servers, then
/// the server and error events that the [UiEventDispatcher] routes to it.
final class CoreStatusNotifierProvider
    extends $NotifierProvider<CoreStatusNotifier, CoreStatus> {
  /// The core's status (`coreStatusProvider`): its first list of servers, then
  /// the server and error events that the [UiEventDispatcher] routes to it.
  CoreStatusNotifierProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'coreStatusProvider',
        isAutoDispose: true,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$coreStatusNotifierHash();

  @$internal
  @override
  CoreStatusNotifier create() => CoreStatusNotifier();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(CoreStatus value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<CoreStatus>(value),
    );
  }
}

String _$coreStatusNotifierHash() =>
    r'f3cf371f27cb2be2d6e6d4d76f0711af5d9b9757';

/// The core's status (`coreStatusProvider`): its first list of servers, then
/// the server and error events that the [UiEventDispatcher] routes to it.

abstract class _$CoreStatusNotifier extends $Notifier<CoreStatus> {
  CoreStatus build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<CoreStatus, CoreStatus>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<CoreStatus, CoreStatus>,
              CoreStatus,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}
