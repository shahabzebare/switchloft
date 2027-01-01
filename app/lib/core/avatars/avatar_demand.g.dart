// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'avatar_demand.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The app's [AvatarDemand], on the core it talks to.

@ProviderFor(avatarDemand)
final avatarDemandProvider = AvatarDemandProvider._();

/// The app's [AvatarDemand], on the core it talks to.

final class AvatarDemandProvider
    extends $FunctionalProvider<AvatarDemand, AvatarDemand, AvatarDemand>
    with $Provider<AvatarDemand> {
  /// The app's [AvatarDemand], on the core it talks to.
  AvatarDemandProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'avatarDemandProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$avatarDemandHash();

  @$internal
  @override
  $ProviderElement<AvatarDemand> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  AvatarDemand create(Ref ref) {
    return avatarDemand(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(AvatarDemand value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<AvatarDemand>(value),
    );
  }
}

String _$avatarDemandHash() => r'5a931740d0c690b4d2730013c51a8d21e447a06a';
