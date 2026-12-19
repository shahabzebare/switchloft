// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'spike_flags.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// Whether the inbox placeholder shows the Spikes entry: [spikesEnabled].
/// Golden tests turn it off, as release builds have it.

@ProviderFor(showSpikes)
final showSpikesProvider = ShowSpikesProvider._();

/// Whether the inbox placeholder shows the Spikes entry: [spikesEnabled].
/// Golden tests turn it off, as release builds have it.

final class ShowSpikesProvider extends $FunctionalProvider<bool, bool, bool>
    with $Provider<bool> {
  /// Whether the inbox placeholder shows the Spikes entry: [spikesEnabled].
  /// Golden tests turn it off, as release builds have it.
  ShowSpikesProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'showSpikesProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$showSpikesHash();

  @$internal
  @override
  $ProviderElement<bool> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  bool create(Ref ref) {
    return showSpikes(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(bool value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<bool>(value),
    );
  }
}

String _$showSpikesHash() => r'aed12c8127cadb2f441bc4aeb8b8b951cd5dd342';
