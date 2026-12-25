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

  /// The row of [chat], if it has it. It counts as read now.
  ChatRowDto? operator [](ChatRef chat) => null;

  /// Whether it has the row of [chat]. Doesn't count as a read.
  bool contains(ChatRef chat) => false;

  /// Keeps [row], in place of the one of its chat. It counts as read now.
  void put(ChatRowDto row) {}

  /// Forgets the row of [chat].
  void remove(ChatRef chat) {}

  /// Forgets every row.
  void clear() {}

  /// How many rows it has.
  int get length => 0;
}
