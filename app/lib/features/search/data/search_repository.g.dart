// GENERATED CODE - DO NOT MODIFY BY HAND

part of 'search_repository.dart';

// **************************************************************************
// RiverpodGenerator
// **************************************************************************

// GENERATED CODE - DO NOT MODIFY BY HAND
// ignore_for_file: type=lint, type=warning
/// How many hits one search page has: [kSearchPageSize]. Tests set a
/// smaller one.

@ProviderFor(searchPageSize)
final searchPageSizeProvider = SearchPageSizeProvider._();

/// How many hits one search page has: [kSearchPageSize]. Tests set a
/// smaller one.

final class SearchPageSizeProvider extends $FunctionalProvider<int, int, int>
    with $Provider<int> {
  /// How many hits one search page has: [kSearchPageSize]. Tests set a
  /// smaller one.
  SearchPageSizeProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'searchPageSizeProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$searchPageSizeHash();

  @$internal
  @override
  $ProviderElement<int> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  int create(Ref ref) {
    return searchPageSize(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(int value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<int>(value),
    );
  }
}

String _$searchPageSizeHash() => r'626ea66188ab25afff3836b4db4ab39ee851a714';

/// The app's [SearchRepository], on the core it talks to.

@ProviderFor(searchRepository)
final searchRepositoryProvider = SearchRepositoryProvider._();

/// The app's [SearchRepository], on the core it talks to.

final class SearchRepositoryProvider
    extends
        $FunctionalProvider<
          SearchRepository,
          SearchRepository,
          SearchRepository
        >
    with $Provider<SearchRepository> {
  /// The app's [SearchRepository], on the core it talks to.
  SearchRepositoryProvider._()
    : super(
        from: null,
        argument: null,
        retry: null,
        name: r'searchRepositoryProvider',
        isAutoDispose: false,
        dependencies: null,
        $allTransitiveDependencies: null,
      );

  @override
  String debugGetCreateSourceHash() => _$searchRepositoryHash();

  @$internal
  @override
  $ProviderElement<SearchRepository> $createElement($ProviderPointer pointer) =>
      $ProviderElement(pointer);

  @override
  SearchRepository create(Ref ref) {
    return searchRepository(ref);
  }

  /// {@macro riverpod.override_with_value}
  Override overrideWithValue(SearchRepository value) {
    return $ProviderOverride(
      origin: this,
      providerOverride: $SyncValueProvider<SearchRepository>(value),
    );
  }
}

String _$searchRepositoryHash() => r'2302c8face9cab03baa3e985b18690b0d76e0094';
