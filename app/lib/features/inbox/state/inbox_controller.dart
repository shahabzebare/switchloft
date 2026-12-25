import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import 'chat_row_cache.dart';
import 'inbox_filter.dart';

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
  return 0;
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
@Riverpod(keepAlive: true)
class InboxController extends _$InboxController {
  @override
  InboxState build() => InboxState(
    filter: const InboxFilter(),
    cache: ChatRowCache(),
    isLoading: true,
  );

  /// Lists the chats of [filter], from its first page.
  void setFilter(InboxFilter filter) {}

  /// Shows [view] instead of the main filter that shows.
  void setView(InboxView view) => setFilter(state.filter.withView(view));

  /// Picks [session]'s chip, or unpicks it.
  void toggleSession(SessionRef session) =>
      setFilter(state.filter.toggleSession(session));

  /// Loads the next page, unless one is on its way or none follows.
  Future<void> loadMore() async {}

  /// Lists the filter again from its first page, after an error.
  void retry() {}

  /// Opens [chat] in the thread area, and selects it.
  void open(ChatRef chat) {}

  /// Selects [chat] without opening it.
  void select(ChatRef chat) {}

  /// Moves the selection [delta] chats down (up when negative), within the
  /// loaded chats.
  void moveSelection(int delta) {}

  /// Opens the selected chat.
  void openSelected() {}

  /// The list got the keyboard focus: with nothing selected, the open chat
  /// is, else the first one.
  void focusList() {}

  /// A row of [chat] shows without its DTO: reads it after this frame, with
  /// the others of the frame (spec M3-09, R11).
  void want(ChatRef chat) {}

  /// Reads the rows [want] asked for now, instead of after the frame.
  @visibleForTesting
  Future<void> fetchWanted() async {}
}
