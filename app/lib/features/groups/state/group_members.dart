import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../data/groups_repository.dart';

part 'group_members.g.dart';

/// How long the member search waits for more typing before it asks the
/// core (spec M3-22, D6).
const Duration groupMembersSearchDebounce = Duration(milliseconds: 150);

/// What a group's member list shows (spec M3-22, R6).
@immutable
final class GroupMembersState {
  /// A list.
  const GroupMembersState({
    this.query = '',
    this.members = const [],
    this.next,
    this.total = 0,
    this.totalMatching = 0,
    this.loading = true,
    this.failed = false,
  });

  /// What the search field says.
  final String query;

  /// The members loaded so far, in the core's order.
  final List<ParticipantDto> members;

  /// Where the next page starts: null after the last.
  final Cursor? next;

  /// How many members the group has.
  final int total;

  /// How many of them the query matches.
  final int totalMatching;

  /// Whether the first page of [query] is on its way.
  final bool loading;

  /// Whether the last read failed.
  final bool failed;

  /// Whether more pages are there.
  bool get hasMore => next != null;

  /// A copy with these fields changed; [next] only with [setNext].
  GroupMembersState copyWith({
    String? query,
    List<ParticipantDto>? members,
    Cursor? next,
    bool setNext = false,
    int? total,
    int? totalMatching,
    bool? loading,
    bool? failed,
  }) => GroupMembersState(
    query: query ?? this.query,
    members: members ?? this.members,
    next: setNext ? next : this.next,
    total: total ?? this.total,
    totalMatching: totalMatching ?? this.totalMatching,
    loading: loading ?? this.loading,
    failed: failed ?? this.failed,
  );
}

/// A group's members, as the core stores them, page by page (spec M3-22,
/// R6): filtered by the search through the core, after
/// [groupMembersSearchDebounce]. They are read again when the group's chat
/// changes, when a member's direct chat does (as its avatar), and when
/// `ContactAvatars` names one of them (D7).
@riverpod
class GroupMembers extends _$GroupMembers {
  /// Goes up with each read from the start: an older answer is dropped.
  int _generation = 0;
  Timer? _debounce;
  Future<void>? _loadingMore;

  @override
  GroupMembersState build(ChatRef chat) {
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listeners = [
      dispatcher.listen(const UiEventKey(UiEventType.chat), _onChat),
      dispatcher.listen(
        UiEventKey(
          UiEventType.contactAvatars,
          SessionRef(serverId: chat.serverId, name: chat.session),
        ),
        _onAvatars,
      ),
    ];
    ref.onDispose(() {
      for (final listener in listeners) {
        listener.dispose();
      }
      _debounce?.cancel();
    });
    unawaited(_load(++_generation, query: '', count: 0));
    return const GroupMembersState();
  }

  GroupsRepository get _repository => ref.read(groupsRepositoryProvider);

  /// The search says [query] now: the core filters after a pause.
  void search(String query) {
    if (query == state.query) return;
    state = state.copyWith(query: query);
    _debounce?.cancel();
    _debounce = Timer(groupMembersSearchDebounce, () {
      unawaited(_load(++_generation, query: query, count: 0));
    });
  }

  /// Reads the next page, once at a time.
  Future<void> loadMore() {
    final cursor = state.next;
    if (cursor == null || state.loading) return Future.value();
    return _loadingMore ??= _more(
      _generation,
      cursor,
    ).whenComplete(() => _loadingMore = null);
  }

  /// Reads what the list shows again, from the start.
  Future<void> reload() =>
      _load(++_generation, query: state.query, count: state.members.length);

  void _onChat(UiEvent event) {
    final changed = switch (event) {
      UiEvent_ChatChanged(:final chat) ||
      UiEvent_ChatRemoved(:final chat) => chat,
      _ => null,
    };
    if (changed == null) return;
    final mine =
        changed == chat ||
        state.members.any((member) => member.directChat == changed);
    if (mine) unawaited(reload());
  }

  void _onAvatars(UiEvent event) {
    if (event is! UiEvent_ContactAvatars) return;
    final ids = event.ids.toSet();
    final named = state.members.any(
      (member) =>
          ids.contains(member.id) ||
          (member.pn != null && ids.contains(member.pn)),
    );
    if (named) unawaited(reload());
  }

  /// Reads [query]'s first page, or as many members as [count] when more
  /// show.
  Future<void> _load(
    int generation, {
    required String query,
    required int count,
  }) async {
    final limit = count.clamp(groupMembersPageSize, 500);
    try {
      final page = await _repository.members(chat, query: query, limit: limit);
      if (!ref.mounted || generation != _generation) return;
      state = state.copyWith(
        members: page.items,
        next: page.next,
        setNext: true,
        total: page.total,
        totalMatching: page.totalMatching,
        loading: false,
        failed: false,
      );
    } on BridgeError {
      if (!ref.mounted || generation != _generation) return;
      state = state.copyWith(loading: false, failed: true);
    }
  }

  Future<void> _more(int generation, Cursor cursor) async {
    try {
      final page = await _repository.members(
        chat,
        query: state.query,
        cursor: cursor,
      );
      if (!ref.mounted || generation != _generation) return;
      state = state.copyWith(
        members: [...state.members, ...page.items],
        next: page.next,
        setNext: true,
        total: page.total,
        totalMatching: page.totalMatching,
        failed: false,
      );
    } on BridgeError {
      if (!ref.mounted || generation != _generation) return;
      state = state.copyWith(failed: true);
    }
  }
}
