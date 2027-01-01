// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'diagnostics_facts.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The facts of this build on this computer. Tests replace them.

@ProviderFor(platformFacts)
final platformFactsProvider = PlatformFactsProvider._();

/// The facts of this build on this computer. Tests replace them.

final class PlatformFactsProvider
    extends $FunctionalProvider<PlatformFacts, PlatformFacts, PlatformFacts>
    with $Provider<PlatformFacts> {
  /// The facts of this build on this computer. Tests replace them.
  PlatformFactsProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'platformFactsProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$platformFactsHash();

  @$internal
  @override
  $ProviderElement<PlatformFacts> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  PlatformFacts create(Ref ref) {
    return platformFacts(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(PlatformFacts value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<PlatformFacts>(value),
    );
  }
}

String _$platformFactsHash() => r'ff7da2624009eb36e9e0177e540876a10a4fc542';
