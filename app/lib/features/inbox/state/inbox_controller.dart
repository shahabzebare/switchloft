import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../data/inbox_repository.dart';
import 'chat_row_cache.dart';
import 'inbox_filter.dart';
import 'inbox_sessions.dart';

part 'inbox_controller.g.dart';

/// One chat in the list, and where it sorts: by [lastTs], then by [pk], both
/// descending (spec M3-09, R11).
@immutable
final class InboxEntry {
  /// An entry.
  const InboxEntry(this.chat, this.lastTs, this.pk);

  /// The entry of [row].
  InboxEntry.of(ChatRowDto row) : this(row.chat, row.lastTs, row.pk);

  /// The chat.
  final ChatRef chat;

  /// Its last message's time, in Unix seconds.
  final int lastTs;

  /// Its number in the core's store.
  final int pk;

  /// Whether this sorts above [other]: newer, or as new with a higher pk.
  bool isAbove(InboxEntry other) =>
      lastTs > other.lastTs || (lastTs == other.lastTs && pk > other.pk);

  @override
  bool operator ==(Object other) =>
      other is InboxEntry &&
      other.chat == chat &&
      other.lastTs == lastTs &&
      other.pk == pk;

  @override
  int get hashCode => Object.hash(chat, lastTs, pk);

  @override
  String toString() => 'InboxEntry(${chat.chatId}, $lastTs, $pk)';
}

/// Where [entry] goes in [entries], which are in the inbox's order: the
/// index of the first entry it sorts above, by binary search.
int placeOf(List<InboxEntry> entries, InboxEntry entry) {
  var low = 0;
  var high = entries.length;
  while (low < high) {
    final middle = (low + high) >> 1;
    if (entry.isAbove(entries[middle])) {
      high = middle;
    } else {
      low = middle + 1;
    }
  }
  return low;
}

/// What the chat list shows (spec M3-09): the loaded chats in order, the
/// filter, and which chat is selected and which is open. The rows
/// themselves are in an LRU of DTOs: see [row].
@immutable
final class InboxState {
  /// A state.
  const InboxState({
    required this.filter,
    required this.cache,
    this.entries = const [],
    this.hasMore = false,
    this.isLoading = false,
    this.isLoadingMore = false,
    this.error,
    this.selected,
    this.open,
    this.revision = 0,
  });

  /// The filter the list shows.
  final InboxFilter filter;

  /// The chats of the pages loaded so far, in the inbox's order.
  final List<InboxEntry> entries;

  /// Whether more pages follow.
  final bool hasMore;

  /// Whether the first page of [filter] is on its way.
  final bool isLoading;

  /// Whether the next page is on its way.
  final bool isLoadingMore;

  /// Why the last page failed, if it did.
  final Object? error;

  /// The chat the keyboard's selection is on (spec M3-09, R8).
  final ChatRef? selected;

  /// The chat open in the thread area.
  final ChatRef? open;

  /// The rows read last: see [row]. It is the controller's, and changes
  /// in place; [revision] says when.
  final ChatRowCache cache;

  /// Goes up whenever a row in the cache changes.
  final int revision;

  /// The row of [chat], if it was read and is still cached.
  ChatRowDto? row(ChatRef chat) => cache[chat];

  /// The list as an [AsyncValue]: loading until the first page of the
  /// filter came, then its entries, or the error of that page.
  AsyncValue<List<InboxEntry>> get list => isLoading
      ? const AsyncLoading()
      : error != null && entries.isEmpty
      ? AsyncError(error!, StackTrace.empty)
      : AsyncData(entries);

  /// This state with these values changed. [error], [selected] and [open]
  /// are set as given, null included, when their `set…` flag is on.
  InboxState copyWith({
    InboxFilter? filter,
    List<InboxEntry>? entries,
    bool? hasMore,
    bool? isLoading,
    bool? isLoadingMore,
    Object? error,
    bool setError = false,
    ChatRef? selected,
    bool setSelected = false,
    ChatRef? open,
    bool setOpen = false,
    int? revision,
  }) => InboxState(
    filter: filter ?? this.filter,
    cache: cache,
    entries: entries ?? this.entries,
    hasMore: hasMore ?? this.hasMore,
    isLoading: isLoading ?? this.isLoading,
    isLoadingMore: isLoadingMore ?? this.isLoadingMore,
    error: setError ? error : this.error,
    selected: setSelected ? selected : this.selected,
    open: setOpen ? open : this.open,
    revision: revision ?? this.revision,
  );
}

/// The inbox's chat list (`inboxControllerProvider`; spec M3-09, R2, R5,
/// R6, R8, R11).
///
/// It holds the loaded pages as [InboxEntry]s and their rows in an LRU, and
/// keeps them up to date from the core's chat events without reading the
/// pages again: a chat that changed is read with `chatRows` and placed by
/// binary search, unless it lands below the loaded pages while more
/// follow: it leaves the list then, and comes with a later page.
@Riverpod(keepAlive: true)
class InboxController extends _$InboxController {
  late InboxRepository _repository;
  late ChatRowCache _cache;

  /// Goes up with each list started (a filter, a retry): answers for an
  /// older one are dropped.
  int _generation = 0;

  /// Where the next page starts.
  Cursor? _next;

  /// The last chat of the last page loaded: the loaded range ends there.
  InboxEntry? _bottom;

  /// The events that came while the first page was on its way. Null once it
  /// came.
  List<UiEvent>? _waiting = [];

  /// The page that is on its way after the loaded ones.
  Future<void>? _loadingMore;

  /// The chats to read once this batch of events is handled.
  final Set<ChatRef> _toRead = {};
  bool _readScheduled = false;

  /// The chats whose rows showed without a DTO, to read after the frame.
  final Set<ChatRef> _wanted = {};
  bool _wantScheduled = false;

  /// The newest read of each chat: a read that a newer event or a removal
  /// overtook is dropped.
  final Map<ChatRef, int> _reads = {};
  int _lastRead = 0;

  /// The sessions removed since they last came (review M1): their chats
  /// stay out of the list, also those that a read or a page brings after
  /// the removal. The store can still list them: a resync deletes a
  /// session's row and keeps its chats.
  final Set<SessionRef> _goneSessions = {};

  @override
  InboxState build() {
    _repository = ref.watch(inboxRepositoryProvider);
    _cache = ChatRowCache();
    const filter = InboxFilter();
    // A core that didn't start is asked nothing: the list shows why.
    final startError = ref.watch(coreStartErrorProvider);
    if (startError != null) {
      _waiting = null;
      return InboxState(filter: filter, cache: _cache, error: startError);
    }
    // Listen first: a change while the first page is read comes as an
    // event, and is applied after it.
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listeners = [
      dispatcher.listen(const UiEventKey(UiEventType.chat), _onChat),
      dispatcher.listen(const UiEventKey(UiEventType.session), _onSession),
    ];
    ref
      ..onDispose(() {
        for (final listener in listeners) {
          listener.dispose();
        }
      })
      // A session of another account has other chats (spec M1-15b, R2).
      ..listen(inboxSessionsProvider, (before, now) {
        if (_otherAccount(before ?? const [], now)) _restart(state.filter);
      });
    final generation = ++_generation;
    _waiting = [];
    unawaited(_firstPage(generation, filter));
    return InboxState(filter: filter, cache: _cache, isLoading: true);
  }

  /// Lists the chats of [filter], from its first page. The open and the
  /// selected chat stay when [filter] lists them.
  void setFilter(InboxFilter filter) {
    if (filter != state.filter) _restart(filter);
  }

  /// Shows [view] instead of the main filter that shows.
  void setView(InboxView view) => setFilter(state.filter.withView(view));

  /// Picks [session]'s chip, or unpicks it.
  void toggleSession(SessionRef session) =>
      setFilter(state.filter.toggleSession(session));

  /// Loads the next page, unless one is on its way or none follows.
  Future<void> loadMore() {
    final current = state;
    if (current.isLoading || !current.hasMore) return Future.value();
    final loading = _loadingMore;
    if (loading != null) return loading;
    late final Future<void> started;
    started = _loadMore(_generation).whenComplete(() {
      if (identical(_loadingMore, started)) _loadingMore = null;
    });
    return _loadingMore = started;
  }

  /// Lists the filter again from its first page, after an error.
  void retry() => _restart(state.filter);

  /// Opens [chat] in the thread area, and selects it.
  void open(ChatRef chat) => state = state.copyWith(
    open: chat,
    setOpen: true,
    selected: chat,
    setSelected: true,
  );

  /// Selects [chat] without opening it.
  void select(ChatRef chat) =>
      state = state.copyWith(selected: chat, setSelected: true);

  /// Moves the selection [delta] chats down (up when negative), within the
  /// loaded chats. With nothing selected, the first chat is.
  void moveSelection(int delta) {
    final entries = state.entries;
    if (entries.isEmpty) return;
    final selected = state.selected;
    final index = selected == null
        ? -1
        : entries.indexWhere((entry) => entry.chat == selected);
    final next = index < 0 ? 0 : (index + delta).clamp(0, entries.length - 1);
    select(entries[next].chat);
  }

  /// Opens the selected chat.
  void openSelected() {
    final selected = state.selected;
    if (selected != null) open(selected);
  }

  /// The list got the keyboard focus: with nothing selected, the open chat
  /// is, else the first one.
  void focusList() {
    if (state.selected != null) return;
    final chat = state.open ?? state.entries.firstOrNull?.chat;
    if (chat != null) select(chat);
  }

  /// A row of [chat] shows without its DTO: reads it after this frame, with
  /// the others of the frame (spec M3-09, R11).
  void want(ChatRef chat) {
    if (_cache.contains(chat)) return;
    _wanted.add(chat);
    if (_wantScheduled) return;
    _wantScheduled = true;
    SchedulerBinding.instance
      ..addPostFrameCallback((_) {
        _wantScheduled = false;
        unawaited(fetchWanted());
      })
      ..ensureVisualUpdate();
  }

  /// How many chats the controller keeps a read token for: none once
  /// nothing is in flight (review L3 on PR #240).
  @visibleForTesting
  int get trackedReads => _reads.length;

  /// Reads the rows [want] asked for now, instead of after the frame.
  @visibleForTesting
  Future<void> fetchWanted() {
    final chats = [..._wanted];
    _wanted.clear();
    return _read(chats);
  }

  // ---- Pages -----------------------------------------------------------------

  /// Starts the list of [filter] again: its first page, then the events
  /// that come meanwhile.
  void _restart(InboxFilter filter) {
    final generation = ++_generation;
    _waiting = [];
    _next = null;
    _bottom = null;
    _loadingMore = null;
    _toRead.clear();
    _wanted.clear();
    final current = state;
    state = current.copyWith(
      filter: filter,
      entries: const [],
      hasMore: false,
      isLoading: true,
      isLoadingMore: false,
      setError: true,
    );
    unawaited(
      _firstPage(
        generation,
        filter,
        open: current.open,
        selected: current.selected,
      ),
    );
  }

  bool _isCurrent(int generation) => ref.mounted && generation == _generation;

  Future<void> _firstPage(
    int generation,
    InboxFilter filter, {
    ChatRef? open,
    ChatRef? selected,
  }) async {
    // A core that didn't start is asked nothing: the list shows why.
    final startError = ref.read(coreStartErrorProvider);
    if (startError != null) {
      _waiting = null;
      state = state.copyWith(
        isLoading: false,
        error: startError,
        setError: true,
      );
      return;
    }
    try {
      final page = await _repository.page(filter);
      final shown = _shown(page.items);
      // The open and selected chats stay if the filter lists them, on this
      // page or a later one.
      final listed = {for (final row in shown) row.chat};
      final kept = {?open, ?selected}.where(listed.contains).toSet();
      final others = [
        for (final chat in {?open, ?selected})
          if (!listed.contains(chat) && !_isGone(chat)) chat,
      ];
      if (others.isNotEmpty) {
        final rows = await _repository.rows(filter, others);
        kept.addAll(_shown(rows).map((row) => row.chat));
      }
      if (!_isCurrent(generation)) return;
      shown.forEach(_cache.put);
      _next = page.next;
      // The page's own end, shown or not: the next page starts below it.
      _bottom = page.items.isEmpty ? null : InboxEntry.of(page.items.last);
      state = state.copyWith(
        filter: filter,
        entries: [for (final row in shown) InboxEntry.of(row)],
        hasMore: page.next != null,
        isLoading: false,
        setError: true,
        open: kept.contains(open) ? open : null,
        setOpen: true,
        selected: kept.contains(selected) ? selected : null,
        setSelected: true,
        revision: state.revision + 1,
      );
      final waiting = _waiting ?? const [];
      _waiting = null;
      waiting.forEach(_apply);
    } on Object catch (error) {
      if (!_isCurrent(generation)) return;
      _waiting = null;
      state = state.copyWith(
        filter: filter,
        entries: const [],
        hasMore: false,
        isLoading: false,
        error: error,
        setError: true,
      );
    }
  }

  Future<void> _loadMore(int generation) async {
    state = state.copyWith(isLoadingMore: true);
    try {
      final page = await _repository.page(state.filter, cursor: _next);
      if (!_isCurrent(generation)) return;
      final shown = _shown(page.items);
      shown.forEach(_cache.put);
      _next = page.next;
      if (page.items.isNotEmpty) _bottom = InboxEntry.of(page.items.last);
      final loaded = {for (final entry in state.entries) entry.chat};
      state = state.copyWith(
        entries: [
          ...state.entries,
          for (final row in shown)
            if (!loaded.contains(row.chat)) InboxEntry.of(row),
        ],
        hasMore: page.next != null,
        isLoadingMore: false,
        setError: true,
        revision: state.revision + 1,
      );
    } on Object catch (error) {
      if (!_isCurrent(generation)) return;
      state = state.copyWith(
        isLoadingMore: false,
        error: error,
        setError: true,
      );
    }
  }

  // ---- Events ----------------------------------------------------------------

  void _onChat(UiEvent event) {
    final waiting = _waiting;
    if (waiting != null) {
      waiting.add(event);
    } else {
      _apply(event);
    }
  }

  void _apply(UiEvent event) {
    switch (event) {
      case UiEvent_ChatChanged(:final chat, :final lastTs, :final pk):
        _changed(InboxEntry(chat, lastTs, pk));
      case UiEvent_ChatRemoved(:final chat, :final mergedInto):
        _removed(chat, mergedInto);
      case _:
        break;
    }
  }

  /// Whether [entry] sorts below the loaded pages while more follow: it
  /// comes with a later page.
  bool _landsBelow(InboxEntry entry) {
    final bottom = _bottom;
    return state.hasMore && bottom != null && bottom.isAbove(entry);
  }

  /// R6, R11: a chat that lands below the loaded pages while more follow
  /// leaves the list unread; any other is read, then placed.
  void _changed(InboxEntry told) {
    if (_landsBelow(told) || _isGone(told.chat)) {
      _overtake(told.chat);
      _withoutChat(told.chat);
      return;
    }
    _toRead.add(told.chat);
    if (_readScheduled) return;
    _readScheduled = true;
    // Once the whole batch is handled: one read for its chats.
    scheduleMicrotask(() {
      _readScheduled = false;
      final chats = [..._toRead];
      _toRead.clear();
      unawaited(_read(chats));
    });
  }

  void _removed(ChatRef chat, ChatRef? mergedInto) {
    _overtake(chat);
    _cache.remove(chat);
    final current = state;
    final wasOpen = current.open == chat;
    final wasSelected = current.selected == chat;
    state = current.copyWith(
      entries: _without(current.entries, chat),
      open: wasOpen ? mergedInto : current.open,
      setOpen: true,
      selected: wasOpen || wasSelected ? mergedInto : current.selected,
      setSelected: true,
    );
    // The survivor opens: its row has to be there.
    if ((wasOpen || wasSelected) && mergedInto != null) {
      unawaited(_read([mergedInto]));
    }
  }

  void _onSession(UiEvent event) {
    switch (event) {
      case UiEvent_SessionRemoved(field0: final session):
        _sessionGone(session);
      case UiEvent_SessionUpsert(field0: final session):
        // Back: its chats count again, and the list reads them.
        final back = SessionRef(serverId: session.serverId, name: session.name);
        if (_goneSessions.remove(back)) _restart(state.filter);
      case _:
        break;
    }
  }

  /// The chats of [session] leave the list, and the reads of them that wait
  /// or are on their way are dropped; until the session comes back, no read
  /// or page brings them again (review M1). A filter that picked it lists
  /// again without it.
  void _sessionGone(SessionRef session) {
    bool ofIt(ChatRef? chat) =>
        chat != null &&
        chat.serverId == session.serverId &&
        chat.session == session.name;
    _goneSessions.add(session);
    final pending = {..._toRead, ..._wanted, ..._reads.keys};
    pending.where(ofIt).forEach(_overtake);
    final current = state;
    if (current.filter.sessions.contains(session)) {
      _restart(current.filter.toggleSession(session));
      return;
    }
    for (final entry in current.entries) {
      if (ofIt(entry.chat)) _cache.remove(entry.chat);
    }
    state = current.copyWith(
      entries: [
        for (final entry in current.entries)
          if (!ofIt(entry.chat)) entry,
      ],
      open: ofIt(current.open) ? null : current.open,
      setOpen: true,
      selected: ofIt(current.selected) ? null : current.selected,
      setSelected: true,
    );
  }

  /// Whether a session in [now] is logged in as another account than in
  /// [before].
  static bool _otherAccount(List<SessionDto> before, List<SessionDto> now) {
    final accounts = {
      for (final session in before)
        (session.serverId, session.name): session.meId,
    };
    return now.any((session) {
      final was = accounts[(session.serverId, session.name)];
      return was != null && session.meId != null && session.meId != was;
    });
  }

  // ---- Reads -----------------------------------------------------------------

  /// Drops any read of [chat] that is on its way: something newer came.
  void _overtake(ChatRef chat) {
    _toRead.remove(chat);
    _wanted.remove(chat);
    _reads[chat] = ++_lastRead;
  }

  /// Reads the rows of [chats], [maxChatRowsPerCall] at a time, and places
  /// each one: by its place, out of the list when its read leaves it out,
  /// or when it lands below the loaded pages while more follow.
  Future<void> _read(List<ChatRef> chats) async {
    final generation = _generation;
    final filter = state.filter;
    for (var start = 0; start < chats.length; start += maxChatRowsPerCall) {
      final batch = chats.sublist(
        start,
        min(start + maxChatRowsPerCall, chats.length),
      );
      final reads = {
        for (final chat in batch) chat: _reads[chat] = ++_lastRead,
      };
      final List<ChatRowDto> rows;
      try {
        rows = await _repository.rows(filter, batch);
      } on Object catch (error) {
        // The rows stay as they were; the next change reads them again.
        debugPrint('the inbox could not read ${batch.length} rows: $error');
        continue;
      }
      if (!_isCurrent(generation)) return;
      final read = {for (final row in rows) row.chat: row};
      var entries = state.entries;
      for (final chat in batch) {
        if (_reads[chat] != reads[chat]) continue;
        _reads.remove(chat);
        entries = _without(entries, chat);
        final row = _isGone(chat) ? null : read[chat];
        if (row == null) {
          _cache.remove(chat);
          continue;
        }
        _cache.put(row);
        final entry = InboxEntry.of(row);
        if (!_landsBelow(entry)) {
          entries = [...entries]..insert(placeOf(entries, entry), entry);
        }
      }
      state = state.copyWith(entries: entries, revision: state.revision + 1);
    }
  }

  /// Whether [chat]'s session was removed and hasn't come back.
  bool _isGone(ChatRef chat) => _goneSessions.contains(
    SessionRef(serverId: chat.serverId, name: chat.session),
  );

  /// [rows] without those of removed sessions.
  List<ChatRowDto> _shown(List<ChatRowDto> rows) => _goneSessions.isEmpty
      ? rows
      : [...rows.where((row) => !_isGone(row.chat))];

  void _withoutChat(ChatRef chat) {
    final entries = _without(state.entries, chat);
    if (!identical(entries, state.entries)) {
      state = state.copyWith(entries: entries);
    }
  }

  /// [entries] without [chat]: the same list when it isn't there.
  static List<InboxEntry> _without(List<InboxEntry> entries, ChatRef chat) {
    final index = entries.indexWhere((entry) => entry.chat == chat);
    return index < 0 ? entries : ([...entries]..removeAt(index));
  }
}
