import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../thread/state/thread_controller.dart';
import '../data/search_repository.dart';

part 'in_chat_search.g.dart';

/// What a thread's search bar shows (spec M3-21, R6).
@immutable
final class InChatSearchState {
  /// A state; closed by default.
  const InChatSearchState({
    this.open = false,
    this.text = '',
    this.hits = const [],
    this.next,
    this.total,
    this.index,
    this.loading = false,
    this.error,
    this.focusRequest = 0,
  });

  /// Whether the bar shows.
  final bool open;

  /// Goes up each time the bar is asked for, open or not: its field takes
  /// the keyboard.
  final int focusRequest;

  /// What was typed.
  final String text;

  /// The hits so far, newest first.
  final List<SearchHitDto> hits;

  /// Where the next page starts; null at the last.
  final Cursor? next;

  /// How many hits there are, up to [kSearchTotalCap]; null before the
  /// first page.
  final int? total;

  /// Which hit shows, in [hits]: 0 is the newest.
  final int? index;

  /// Whether a page is on its way.
  final bool loading;

  /// Why the search failed, if it did.
  final Object? error;

  /// Whether there is something to search for.
  bool get hasQuery => text.trim().isNotEmpty;

  /// This state with these values changed; [next], [total], [index] and
  /// [error] as given, null included, when their `set…` flag is on.
  InChatSearchState copyWith({
    bool? open,
    String? text,
    List<SearchHitDto>? hits,
    Cursor? next,
    bool setNext = false,
    int? total,
    bool setTotal = false,
    int? index,
    bool setIndex = false,
    bool? loading,
    Object? error,
    bool setError = false,
    int? focusRequest,
  }) => InChatSearchState(
    open: open ?? this.open,
    focusRequest: focusRequest ?? this.focusRequest,
    text: text ?? this.text,
    hits: hits ?? this.hits,
    next: setNext ? next : this.next,
    total: setTotal ? total : this.total,
    index: setIndex ? index : this.index,
    loading: loading ?? this.loading,
    error: setError ? error : this.error,
  );
}

/// A thread's search (`inChatSearchProvider(chat)`; spec M3-21, R6): what
/// was typed, searched in the chat 250 ms after the last change, and which
/// hit shows. The newest hit shows first; next goes to an older hit,
/// previous to a newer one, each a jump of the thread to its message,
/// highlighted (`jumpToMessage`, through `messages_around`). Past the hits
/// loaded, next loads the search's next page. What fails is logged by its
/// type only.
@riverpod
class InChatSearch extends _$InChatSearch {
  Timer? _debounce;

  /// Goes up with each search: an older one's answers are dropped.
  int _generation = 0;

  @override
  InChatSearchState build(ChatRef chat) {
    ref.onDispose(() => _debounce?.cancel());
    return const InChatSearchState();
  }

  /// Shows the bar, its field ready to type.
  void open() =>
      state = state.copyWith(open: true, focusRequest: state.focusRequest + 1);

  /// Hides the bar, and forgets the search.
  void close() {
    _debounce?.cancel();
    _generation++;
    state = const InChatSearchState();
  }

  /// Searches the chat for [text], once typing stops.
  void setText(String text) {
    if (text == state.text) return;
    _debounce?.cancel();
    final generation = ++_generation;
    state = state.copyWith(
      text: text,
      hits: const [],
      setNext: true,
      setTotal: true,
      setIndex: true,
      loading: text.trim().isNotEmpty,
      setError: true,
    );
    if (!state.hasQuery) return;
    _debounce = Timer(kSearchDebounce, () => unawaited(_first(generation)));
  }

  SearchQueryDto _query(Cursor? cursor) => SearchQueryDto(
    text: state.text,
    sessions: const [],
    chat: chat,
    cursor: cursor,
    limit: ref.read(searchPageSizeProvider),
  );

  Future<void> _first(int generation) async {
    try {
      final page = await ref
          .read(searchRepositoryProvider)
          .search(_query(null));
      if (!ref.mounted || generation != _generation) return;
      final found = page.items.isNotEmpty;
      state = state.copyWith(
        hits: page.items,
        next: page.next,
        setNext: true,
        total: page.total,
        setTotal: true,
        index: found ? 0 : null,
        setIndex: true,
        loading: false,
      );
      if (found) _jump(0);
    } on Object catch (error) {
      if (!ref.mounted || generation != _generation) return;
      debugPrint('the search in the chat failed: ${error.runtimeType}');
      state = state.copyWith(loading: false, error: error, setError: true);
    }
  }

  /// Shows the next hit, which is older (Enter). Past the hits loaded, it
  /// loads the next page first.
  Future<void> next() async {
    final index = state.index;
    if (index == null || state.loading) return;
    if (index + 1 >= state.hits.length) {
      final cursor = state.next;
      if (cursor == null) return;
      final generation = _generation;
      state = state.copyWith(loading: true);
      try {
        final page = await ref
            .read(searchRepositoryProvider)
            .search(_query(cursor));
        if (!ref.mounted || generation != _generation) return;
        state = state.copyWith(
          hits: [...state.hits, ...page.items],
          next: page.next,
          setNext: true,
          loading: false,
        );
      } on Object catch (error) {
        if (!ref.mounted || generation != _generation) return;
        debugPrint(
          'the search in the chat could not go on: '
          '${error.runtimeType}',
        );
        state = state.copyWith(loading: false);
        return;
      }
      if (index + 1 >= state.hits.length) return;
    }
    _show(index + 1);
  }

  /// Shows the previous hit, which is newer (Shift+Enter).
  Future<void> previous() async {
    final index = state.index;
    if (index == null || index == 0 || state.loading) return;
    _show(index - 1);
  }

  void _show(int index) {
    state = state.copyWith(index: index, setIndex: true);
    _jump(index);
  }

  /// Jumps the thread to hit [index], highlighted.
  void _jump(int index) {
    final hit = state.hits[index];
    unawaited(
      ref.read(threadControllerProvider(chat).notifier).jumpToMessage(hit.msg),
    );
  }
}
