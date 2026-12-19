// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'core_status.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The core's status (`coreStatusProvider`): the servers as
/// `serversProvider` has them (its list, then the server events; spec
/// M1-20), and the error events that the [UiEventDispatcher] routes here.

@ProviderFor(CoreStatusNotifier)
final coreStatusProvider = CoreStatusNotifierProvider._();

/// The core's status (`coreStatusProvider`): the servers as
/// `serversProvider` has them (its list, then the server events; spec
/// M1-20), and the error events that the [UiEventDispatcher] routes here.
final class CoreStatusNotifierProvider
    extends $NotifierProvider<CoreStatusNotifier, CoreStatus> {
  /// The core's status (`coreStatusProvider`): the servers as
  /// `serversProvider` has them (its list, then the server events; spec
  /// M1-20), and the error events that the [UiEventDispatcher] routes here.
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
    r'5621b18aa62aebffa70a198795aa988fa6bca1dc';

/// The core's status (`coreStatusProvider`): the servers as
/// `serversProvider` has them (its list, then the server events; spec
/// M1-20), and the error events that the [UiEventDispatcher] routes here.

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
