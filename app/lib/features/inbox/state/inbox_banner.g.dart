// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'inbox_banner.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// What the banner slot shows (spec M3-09, R7): the restriction banner of
/// #55 once it is built; nothing until then. Goldens set a stand-in.

@ProviderFor(inboxBanner)
final inboxBannerProvider = InboxBannerProvider._();

/// What the banner slot shows (spec M3-09, R7): the restriction banner of
/// #55 once it is built; nothing until then. Goldens set a stand-in.

final class InboxBannerProvider
    extends
        $FunctionalProvider<
          InboxBannerBuilder,
          InboxBannerBuilder,
          InboxBannerBuilder
        >
    with $Provider<InboxBannerBuilder> {
  /// What the banner slot shows (spec M3-09, R7): the restriction banner of
  /// #55 once it is built; nothing until then. Goldens set a stand-in.
  InboxBannerProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'inboxBannerProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$inboxBannerHash();

  @$internal
  @override
  $ProviderElement<InboxBannerBuilder> $createElement(
    $ProviderPointer pointer,
  ) => $ProviderElement(pointer);

  @override
  InboxBannerBuilder create(Ref ref) {
    return inboxBanner(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(InboxBannerBuilder value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<InboxBannerBuilder>(value),
    );
  }
}

String _$inboxBannerHash() => r'28c0c59dde2b56dc02adbfbc324f716f1e2925d7';
