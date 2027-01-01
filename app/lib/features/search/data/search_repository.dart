import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'search_repository.g.dart';

/// How long typing has to stop before a search runs (spec M3-21, R8).
const Duration kSearchDebounce = Duration(milliseconds: 250);

/// The core counts a search's hits up to this many: a total of this many
/// means this many or more (spec M3-21, design notes).
const int kSearchTotalCap = 1000;

/// How many hits one search page has: [kSearchPageSize]. Tests set a
/// smaller one.
@Riverpod(keepAlive: true)
int searchPageSize(Ref ref) => kSearchPageSize;

/// How many hits one search page has, unless a test says otherwise.
const int kSearchPageSize = 50;

/// The search's calls to the core (spec M3-21). Every call throws the
/// core's [BridgeError] when it fails.
class SearchRepository {
  /// The search calls of [core].
  const SearchRepository(this._core);

  final CoreApi _core;

  /// One page of hits for [query]: see [CoreApi.search].
  Future<SearchPageDto> search(SearchQueryDto query) => _core.search(query);
}

/// The app's [SearchRepository], on the core it talks to.
@Riverpod(keepAlive: true)
SearchRepository searchRepository(Ref ref) =>
    SearchRepository(ref.watch(coreApiProvider));
