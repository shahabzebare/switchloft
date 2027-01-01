// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'global_search.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// The global search (spec M3-21, R5, R7, R8): what was typed and the
/// filters, searched 250 ms after the last change, a page at a time. A
/// newer search drops the answers of older ones. What fails is logged by
/// its type only: its text could hold what was typed.

@ProviderFor(GlobalSearch)
final globalSearchProvider = GlobalSearchProvider._();

/// The global search (spec M3-21, R5, R7, R8): what was typed and the
/// filters, searched 250 ms after the last change, a page at a time. A
/// newer search drops the answers of older ones. What fails is logged by
/// its type only: its text could hold what was typed.
final class GlobalSearchProvider
    extends $NotifierProvider<GlobalSearch, GlobalSearchState> {
  /// The global search (spec M3-21, R5, R7, R8): what was typed and the
  /// filters, searched 250 ms after the last change, a page at a time. A
  /// newer search drops the answers of older ones. What fails is logged by
  /// its type only: its text could hold what was typed.
  GlobalSearchProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'globalSearchProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$globalSearchHash();

  @$internal
  @override
  GlobalSearch create() => GlobalSearch();

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(GlobalSearchState value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<GlobalSearchState>(value),
    );
  }
}

String _$globalSearchHash() => r'31d7a4a1f15a15191905d9c5d0b925665aecf169';

/// The global search (spec M3-21, R5, R7, R8): what was typed and the
/// filters, searched 250 ms after the last change, a page at a time. A
/// newer search drops the answers of older ones. What fails is logged by
/// its type only: its text could hold what was typed.

abstract class _$GlobalSearch extends $Notifier<GlobalSearchState> {
  GlobalSearchState build();
  @$mustCallSuper
  @override
  WhenComplete runBuild() {
    final ref = this.ref as $Ref<GlobalSearchState, GlobalSearchState>;
    final element =
        ref.element
            as $ClassProviderElement<
              AnyNotifier<GlobalSearchState, GlobalSearchState>,
              GlobalSearchState,
              Object?,
              Object?
            >;
    return element.handleCreate(ref, build);
  }
}
