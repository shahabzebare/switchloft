// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'privacy.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The privacy switches: `privacySettingsProvider`. They start as stored.

@ProviderFor(PrivacySettingsNotifier)
final privacySettingsProvider = PrivacySettingsNotifierProvider._();

/// The privacy switches: `privacySettingsProvider`. They start as stored.
final class PrivacySettingsNotifierProvider
    extends $NotifierProvider<PrivacySettingsNotifier, PrivacySettings> {
  /// The privacy switches: `privacySettingsProvider`. They start as stored.
  PrivacySettingsNotifierProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'privacySettingsProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$privacySettingsNotifierHash();

  @$internal
  @override
  PrivacySettingsNotifier create() => PrivacySettingsNotifier();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(PrivacySettings value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<PrivacySettings>(value),
    );
  }
}

String _$privacySettingsNotifierHash() =>
    r'f569bc51920ef5bbf8e56ad46843f0e036b13127';

/// The privacy switches: `privacySettingsProvider`. They start as stored.

abstract class _$PrivacySettingsNotifier extends $Notifier<PrivacySettings> {
  PrivacySettings build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<PrivacySettings, PrivacySettings>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<PrivacySettings, PrivacySettings>,
              PrivacySettings,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}
