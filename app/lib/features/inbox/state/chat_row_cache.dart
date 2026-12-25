import 'dart:collection';

import '../../../core/bridge/core_api.dart';

/// The rows the inbox read last, by chat, and no more than [capacity] of
/// them (spec M3-09; plan §5.2): the list holds chats as keys, and a row
/// whose DTO was dropped is read again when it shows.
///
/// Reading a row with [operator []] makes it the newest; when a row is
/// added past [capacity], the one read longest ago goes.
class ChatRowCache {
  /// An empty cache of at most [capacity] rows.
  ChatRowCache({this.capacity = 500});

  /// How many rows it keeps.
  final int capacity;

  /// The rows, read longest ago first.
  final LinkedHashMap<ChatRef, ChatRowDto> _rows = LinkedHashMap();

  /// The row of [chat], if it has it. It counts as read now.
  ChatRowDto? operator [](ChatRef chat) {
    final row = _rows.remove(chat);
    if (row != null) _rows[chat] = row;
    return row;
  }

  /// The row of [chat], if it has it, without counting as a read: for a
  /// widget's selector, which runs on every change.
  ChatRowDto? peek(ChatRef chat) => _rows[chat];

  /// Whether it has the row of [chat]. Doesn't count as a read.
  bool contains(ChatRef chat) => _rows.containsKey(chat);

  /// Keeps [row], in place of the one of its chat. It counts as read now.
  void put(ChatRowDto row) {
    _rows
      ..remove(row.chat)
      ..[row.chat] = row;
    while (_rows.length > capacity) {
      _rows.remove(_rows.keys.first);
    }
  }

  /// Forgets the row of [chat].
  void remove(ChatRef chat) => _rows.remove(chat);

  /// Forgets every row.
  void clear() => _rows.clear();

  /// How many rows it has.
  int get length => _rows.length;
}
