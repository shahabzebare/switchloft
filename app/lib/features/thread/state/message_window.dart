import 'package:flutter/foundation.dart';

import '../../../core/bridge/core_api.dart';

/// The most message DTOs a thread keeps in memory (spec M3-10, R9).
const int kMessageWindowCap = 600;

/// A message that shows, to re-anchor the thread on, and how far the scroll
/// position moves so that it stays where it is: see [MessageWindow.trim].
typedef AnchorCandidate = ({int pk, double shift});

/// What a [MessageWindow.trim] did.
@immutable
final class TrimResult {
  /// A result.
  const TrimResult({this.dropped = 0, this.reanchored = false, this.shift = 0});

  /// How many messages went.
  final int dropped;

  /// Whether the anchor moved to the candidate.
  final bool reanchored;

  /// The candidate's shift, when [reanchored].
  final double shift;
}

/// What the thread's two slivers show (plan §5.4).
@immutable
final class ThreadLayout {
  const ThreadLayout._(this.older, this.newer);

  /// Nothing loaded.
  static const ThreadLayout empty = ThreadLayout._([], []);

  /// The centre sliver: the entries above the anchor, newest first.
  final List<int> older;

  /// Below the centre: the entries from the anchor on, oldest first.
  final List<int> newer;

  /// Whether an entry is a day's date separator rather than a message.
  static bool isDay(int key) => key < 0;

  /// The key of [day]'s separator.
  static int dayKey(DateTime day) => throw UnimplementedError();

  /// The day of a separator's key.
  static DateTime dayOf(int key) => throw UnimplementedError();

  /// The index of [key] in [older].
  int? olderIndexOf(int key) => throw UnimplementedError();

  /// The index of [key] in [newer].
  int? newerIndexOf(int key) => throw UnimplementedError();
}

/// The loaded part of one chat's thread (spec M3-10, R2, R3, R9).
class MessageWindow {
  /// An empty window that keeps at most [cap] messages.
  MessageWindow({this.cap = kMessageWindowCap});

  /// The most messages it keeps.
  final int cap;

  /// Whether a page came.
  bool get isLoaded => throw UnimplementedError();

  /// How many messages are loaded.
  int get length => throw UnimplementedError();

  /// Where older messages page from; null once the chat's start is loaded.
  Cursor? get olderCursor => throw UnimplementedError();

  /// Where newer messages page from; null once the newest is loaded.
  Cursor? get newerCursor => throw UnimplementedError();

  /// Whether the chat's oldest message is loaded.
  bool get reachedOldest => throw UnimplementedError();

  /// Whether the chat's newest message is loaded: new ones go at the end.
  bool get reachedNewest => throw UnimplementedError();

  /// Every loaded message, oldest first.
  List<MessageDto> get messages => throw UnimplementedError();

  /// The loaded message [pk].
  MessageDto? message(int pk) => throw UnimplementedError();

  /// Whether message [pk] is loaded.
  bool contains(int pk) => throw UnimplementedError();

  /// The oldest loaded message.
  MessageDto? get oldest => throw UnimplementedError();

  /// The newest loaded message.
  MessageDto? get newest => throw UnimplementedError();

  /// What the slivers show.
  ThreadLayout get layout => throw UnimplementedError();

  /// Replaces everything with [page].
  void replace(MessagePage page, {int? anchorPk}) => throw UnimplementedError();

  /// Adds an older page.
  void addOlder(MessagePage page) => throw UnimplementedError();

  /// Adds a newer page.
  void addNewer(MessagePage page) => throw UnimplementedError();

  /// Adds new messages at the end.
  void addLive(List<MessageDto> rows) => throw UnimplementedError();

  /// Adds a message inside the loaded range.
  bool insertWithin(MessageDto row) => throw UnimplementedError();

  /// Replaces loaded messages.
  bool update(Iterable<MessageDto> rows) => throw UnimplementedError();

  /// Drops pages over the cap.
  TrimResult trim({
    required int firstVisible,
    required int lastVisible,
    AnchorCandidate? anchor,
  }) => throw UnimplementedError();
}
