import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../inbox/state/inbox_controller.dart';
import '../../thread/state/pending_jump.dart';
import '../../thread/state/thread_controller.dart';
import '../data/search_repository.dart';

part 'global_search.g.dart';

/// The global search's filters (spec M3-21, R5).
@immutable
final class SearchFilters {
  /// Filters; none set by default.
  const SearchFilters({
    this.sessions = const {},
    this.sender = '',
    this.from,
    this.to,
  });

  /// Only these sessions' messages; every session's when empty.
  final Set<SessionRef> sessions;

  /// Only messages from a sender with this id or name; any when empty.
  final String sender;

  /// Only messages from this day on, by the local clock.
  final DateTime? from;

  /// Only messages up to the end of this day, by the local clock.
  final DateTime? to;

  @override
  bool operator ==(Object other) =>
      other is SearchFilters &&
      setEquals(other.sessions, sessions) &&
      other.sender == sender &&
      other.from == from &&
      other.to == to;

  @override
  int get hashCode =>
      Object.hash(Object.hashAllUnordered(sessions), sender, from, to);
}

/// The hits of one chat, in the order the panel shows them (spec M3-21,
/// R5): newest first.
@immutable
final class SearchGroup {
  /// The hits of [chat].
  const SearchGroup(this.chat, this.hits);

  /// The chat.
  final ChatRef chat;

  /// Its hits, newest first. Each has the chat's name and session.
  final List<SearchHitDto> hits;
}

/// What the global search panel shows (spec M3-21, R5).
@immutable
final class GlobalSearchState {
  /// A state; closed and empty by default.
  const GlobalSearchState({
    this.open = false,
    this.text = '',
    this.filters = const SearchFilters(),
    this.hits = const [],
    this.next,
    this.total,
    this.loading = false,
    this.loadingMore = false,
    this.error,
    this.focusRequest = 0,
  });

  /// Whether the panel shows, in the chat list's place.
  final bool open;

  /// Goes up each time the panel is asked for, open or not: its field takes
  /// the keyboard.
  final int focusRequest;

  /// What was typed.
  final String text;

  /// The filters.
  final SearchFilters filters;

  /// The hits so far, newest first.
  final List<SearchHitDto> hits;

  /// Where the next page starts; null at the last.
  final Cursor? next;

  /// How many hits there are, up to [kSearchTotalCap]; null before the first
  /// page.
  final int? total;

  /// Whether the first page is on its way.
  final bool loading;

  /// Whether a next page is on its way.
  final bool loadingMore;

  /// Why the search failed, if it did.
  final Object? error;

  /// The hits grouped by chat: the chats in the order of their newest hit,
  /// each chat's hits newest first.
  List<SearchGroup> get groups {
    final byChat = <ChatRef, List<SearchHitDto>>{};
    for (final hit in hits) {
      (byChat[hit.chat] ??= []).add(hit);
    }
    return [
      for (final MapEntry(key: chat, value: hits) in byChat.entries)
        SearchGroup(chat, hits),
    ];
  }

  /// Whether there is something to search for.
  bool get hasQuery => text.trim().isNotEmpty;

  /// This state with these values changed; [next] and [error] as given,
  /// null included, when their `set…` flag is on.
  GlobalSearchState copyWith({
    bool? open,
    String? text,
    SearchFilters? filters,
    List<SearchHitDto>? hits,
    Cursor? next,
    bool setNext = false,
    int? total,
    bool setTotal = false,
    bool? loading,
    bool? loadingMore,
    Object? error,
    bool setError = false,
    int? focusRequest,
  }) => GlobalSearchState(
    open: open ?? this.open,
    focusRequest: focusRequest ?? this.focusRequest,
    text: text ?? this.text,
    filters: filters ?? this.filters,
    hits: hits ?? this.hits,
    next: setNext ? next : this.next,
    total: setTotal ? total : this.total,
    loading: loading ?? this.loading,
    loadingMore: loadingMore ?? this.loadingMore,
    error: setError ? error : this.error,
  );
}

/// The global search (spec M3-21, R5, R7, R8): what was typed and the
/// filters, searched 250 ms after the last change, a page at a time. A
/// newer search drops the answers of older ones. What fails is logged by
/// its type only: its text could hold what was typed.
@Riverpod(keepAlive: true)
class GlobalSearch extends _$GlobalSearch {
  Timer? _debounce;

  /// Goes up with each search: an older one's answers are dropped.
  int _generation = 0;

  @override
  GlobalSearchState build() {
    ref.onDispose(() => _debounce?.cancel());
    return const GlobalSearchState();
  }

  /// Shows the panel, its field ready to type.
  void open() =>
      state = state.copyWith(open: true, focusRequest: state.focusRequest + 1);

  /// Hides the panel, and forgets the search.
  void close() {
    _debounce?.cancel();
    _generation++;
    state = const GlobalSearchState();
  }

  /// Searches for [text], once typing stops.
  void setText(String text) {
    if (text == state.text) return;
    state = state.copyWith(text: text);
    _schedule();
  }

  /// Searches with [filters], once typing stops.
  void setFilters(SearchFilters filters) {
    if (filters == state.filters) return;
    state = state.copyWith(filters: filters);
    _schedule();
  }

  /// Searches again, after an error.
  void retry() {
    if (state.error == null) return;
    _schedule(now: true);
  }

  /// Starts the search over after [kSearchDebounce], or [now]: the hits
  /// stay until the new ones come.
  void _schedule({bool now = false}) {
    _debounce?.cancel();
    final generation = ++_generation;
    if (!state.hasQuery) {
      state = state.copyWith(
        hits: const [],
        setNext: true,
        setTotal: true,
        loading: false,
        loadingMore: false,
        setError: true,
      );
      return;
    }
    state = state.copyWith(loading: true, setError: true);
    if (now) {
      unawaited(_first(generation));
    } else {
      _debounce = Timer(kSearchDebounce, () => unawaited(_first(generation)));
    }
  }

  /// The query for what was typed and the filters, from [cursor].
  SearchQueryDto _query(Cursor? cursor) {
    final SearchFilters(:sessions, :sender, :from, :to) = state.filters;
    final trimmed = sender.trim();
    return SearchQueryDto(
      text: state.text,
      sessions: [...sessions],
      sender: trimmed.isEmpty ? null : trimmed,
      fromTs: from == null ? null : _seconds(_startOfDay(from)),
      // The start of the next day, not 24 hours on: a day the clocks
      // change is 23 or 25 hours long.
      toTs: to == null
          ? null
          : _seconds(DateTime(to.year, to.month, to.day + 1)) - 1,
      cursor: cursor,
      limit: ref.read(searchPageSizeProvider),
    );
  }

  Future<void> _first(int generation) async {
    try {
      final page = await ref
          .read(searchRepositoryProvider)
          .search(_query(null));
      if (!ref.mounted || generation != _generation) return;
      state = state.copyWith(
        hits: page.items,
        next: page.next,
        setNext: true,
        total: page.total,
        setTotal: true,
        loading: false,
        loadingMore: false,
      );
    } on Object catch (error) {
      if (!ref.mounted || generation != _generation) return;
      debugPrint('the search failed: ${error.runtimeType}');
      state = state.copyWith(loading: false, error: error, setError: true);
    }
  }

  /// Loads the next page, unless one is on its way or this is the last.
  Future<void> loadMore() async {
    final next = state.next;
    if (next == null || state.loading || state.loadingMore) return;
    final generation = _generation;
    state = state.copyWith(loadingMore: true);
    try {
      final page = await ref
          .read(searchRepositoryProvider)
          .search(_query(next));
      if (!ref.mounted || generation != _generation) return;
      state = state.copyWith(
        hits: [...state.hits, ...page.items],
        next: page.next,
        setNext: true,
        loadingMore: false,
      );
    } on Object catch (error) {
      if (!ref.mounted || generation != _generation) return;
      debugPrint('the search could not load more: ${error.runtimeType}');
      // The list shows what it has; scrolling to its end asks again.
      state = state.copyWith(loadingMore: false);
    }
  }

  /// Opens [hit]'s chat and jumps to its message, highlighted (R5). A chat
  /// that is open already jumps at once; another one opens at the message
  /// through its thread's pending jump. The panel stays, for the next hit.
  Future<JumpResult?> openHit(SearchHitDto hit) async {
    final inbox = ref.read(inboxControllerProvider);
    if (inbox.open == hit.chat) {
      return ref
          .read(threadControllerProvider(hit.chat).notifier)
          .jumpToMessage(hit.msg);
    }
    ref.read(pendingJumpProvider.notifier).set(ThreadJump(hit.chat, hit.msg));
    ref.read(inboxControllerProvider.notifier).open(hit.chat);
    return null;
  }
}

DateTime _startOfDay(DateTime day) => DateTime(day.year, day.month, day.day);

int _seconds(DateTime time) => time.millisecondsSinceEpoch ~/ 1000;
