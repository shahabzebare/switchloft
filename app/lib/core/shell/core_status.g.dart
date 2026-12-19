// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'core_status.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The core's status, from its first list of servers and then its events.

@ProviderFor(CoreStatusNotifier)
final coreStatusProvider = CoreStatusNotifierProvider._();

/// The core's status, from its first list of servers and then its events.
final class CoreStatusNotifierProvider
    extends $NotifierProvider<CoreStatusNotifier, CoreStatus> {
  /// The core's status, from its first list of servers and then its events.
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
    r'2121aa6ad6e143e91c31c6128ba519d3962b156f';

/// The core's status, from its first list of servers and then its events.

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
