// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'core_providers.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The core that the app talks to. `runSwitchloft` sets the one it started;
/// tests set a `FakeCoreApi`.

@ProviderFor(coreApi)
final coreApiProvider = CoreApiProvider._();

/// The core that the app talks to. `runSwitchloft` sets the one it started;
/// tests set a `FakeCoreApi`.

final class CoreApiProvider
    extends $FunctionalProvider<CoreApi, CoreApi, CoreApi>
    with $Provider<CoreApi> {
  /// The core that the app talks to. `runSwitchloft` sets the one it started;
  /// tests set a `FakeCoreApi`.
  CoreApiProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'coreApiProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$coreApiHash();

  @$internal
  @override
  $ProviderElement<CoreApi> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  CoreApi create(Ref ref) {
    return coreApi(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(CoreApi value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<CoreApi>(value),
    );
  }
}

String _$coreApiHash() => r'a98b858d78d358d7026db75a53955cc4fc995e8c';

/// Why the core didn't start, or null when it did. `runSwitchloft` sets it.

@ProviderFor(coreStartError)
final coreStartErrorProvider = CoreStartErrorProvider._();

/// Why the core didn't start, or null when it did. `runSwitchloft` sets it.

final class CoreStartErrorProvider
    extends $FunctionalProvider<BridgeError?, BridgeError?, BridgeError?>
    with $Provider<BridgeError?> {
  /// Why the core didn't start, or null when it did. `runSwitchloft` sets it.
  CoreStartErrorProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'coreStartErrorProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$coreStartErrorHash();

  @$internal
  @override
  $ProviderElement<BridgeError?> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  BridgeError? create(Ref ref) {
    return coreStartError(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(BridgeError? value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<BridgeError?>(value),
    );
  }
}

String _$coreStartErrorHash() => r'aeb6ecfb76bbc59ba0305b09a783b17db2b4cfc5';

/// What the core said about itself when it started (its versions), or null
/// when it didn't start. `runSwitchloft` sets it.

@ProviderFor(appInfo)
final appInfoProvider = AppInfoProvider._();

/// What the core said about itself when it started (its versions), or null
/// when it didn't start. `runSwitchloft` sets it.

final class AppInfoProvider
    extends $FunctionalProvider<AppInfo?, AppInfo?, AppInfo?>
    with $Provider<AppInfo?> {
  /// What the core said about itself when it started (its versions), or null
  /// when it didn't start. `runSwitchloft` sets it.
  AppInfoProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'appInfoProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$appInfoHash();

  @$internal
  @override
  $ProviderElement<AppInfo?> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  AppInfo? create(Ref ref) {
    return appInfo(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(AppInfo? value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<AppInfo?>(value),
    );
  }
}

String _$appInfoHash() => r'74b97b250a0710d06528a20e4b3e9a7015ebfba3';
