// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'startup_settings.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// What the app starts with. `startSwitchloft` sets what it read from the
/// core before the first frame; without that, both are system.

@ProviderFor(startupSettings)
final startupSettingsProvider = StartupSettingsProvider._();

/// What the app starts with. `startSwitchloft` sets what it read from the
/// core before the first frame; without that, both are system.

final class StartupSettingsProvider
    extends
        $FunctionalProvider<StartupSettings, StartupSettings, StartupSettings>
    with $Provider<StartupSettings> {
  /// What the app starts with. `startSwitchloft` sets what it read from the
  /// core before the first frame; without that, both are system.
  StartupSettingsProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'startupSettingsProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$startupSettingsHash();

  @$internal
  @override
  $ProviderElement<StartupSettings> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  StartupSettings create(Ref ref) {
    return startupSettings(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(StartupSettings value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<StartupSettings>(value),
    );
  }
}

String _$startupSettingsHash() => r'd97cd7833574cfe605e524ab38f4301305536d2b';
