// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'avatar_demand.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// Which avatars the lists show now, and the one caller of
/// `CoreApi.ensureAvatars` (spec M3-17, R2; spec M3-22, D7). Each call of
/// it replaces the one before, so each list says what it shows here, and
/// this sends the union of every list's: the inbox's first, each chat
/// once, whenever one of them changes.

@ProviderFor(AvatarDemand)
final avatarDemandProvider = AvatarDemandProvider._();

/// Which avatars the lists show now, and the one caller of
/// `CoreApi.ensureAvatars` (spec M3-17, R2; spec M3-22, D7). Each call of
/// it replaces the one before, so each list says what it shows here, and
/// this sends the union of every list's: the inbox's first, each chat
/// once, whenever one of them changes.
final class AvatarDemandProvider
    extends $NotifierProvider<AvatarDemand, Map<AvatarSource, List<ChatRef>>> {
  /// Which avatars the lists show now, and the one caller of
  /// `CoreApi.ensureAvatars` (spec M3-17, R2; spec M3-22, D7). Each call of
  /// it replaces the one before, so each list says what it shows here, and
  /// this sends the union of every list's: the inbox's first, each chat
  /// once, whenever one of them changes.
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
  AvatarDemand create() => AvatarDemand();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(Map<AvatarSource, List<ChatRef>> value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<Map<AvatarSource, List<ChatRef>>>(
        value,
      ),
    );
  }
}

String _$avatarDemandHash() => r'57cc1d888190ebe0a13ef56ed1b2b57d6c5f2045';

/// Which avatars the lists show now, and the one caller of
/// `CoreApi.ensureAvatars` (spec M3-17, R2; spec M3-22, D7). Each call of
/// it replaces the one before, so each list says what it shows here, and
/// this sends the union of every list's: the inbox's first, each chat
/// once, whenever one of them changes.

abstract class _$AvatarDemand
    extends $Notifier<Map<AvatarSource, List<ChatRef>>> {
  Map<AvatarSource, List<ChatRef>> build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref =
        this.ref
            as $Ref<
              Map<AvatarSource, List<ChatRef>>,
              Map<AvatarSource, List<ChatRef>>
            >;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<
                Map<AvatarSource, List<ChatRef>>,
                Map<AvatarSource, List<ChatRef>>
              >,
              Map<AvatarSource, List<ChatRef>>,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}
