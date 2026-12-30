import 'package:flutter/foundation.dart';

import '../../../core/bridge/core_api.dart';

/// The most message DTOs a thread keeps in memory (spec M3-10, R9).
const int kMessageWindowCap = 600;

/// How many live messages go in one page of a window, so the cap can drop
/// them a page at a time.
const int kLivePageSize = 50;

/// A message that shows, to re-anchor the thread on, and how far the scroll
/// position moves so that it stays where it is: see [MessageWindow.trim].
typedef AnchorCandidate = ({int pk, double shift});

/// An end of a [MessageWindow].
enum ThreadEnd {
  /// Its oldest message's.
  oldest,

  /// Its newest message's.
  newest,
}

/// What a [MessageWindow.trim] did.
@immutable
final class TrimResult {
  /// A result.
  const TrimResult({this.dropped = 0, this.reanchored = false, this.shift = 0});

  /// How many messages went.
  final int dropped;

  /// Whether the anchor moved to the candidate: the view moves its scroll
  /// position by [shift] in the same layout as the new slivers.
  final bool reanchored;

  /// The candidate's shift, when [reanchored].
  final double shift;
}

/// What the thread's two slivers show (plan §5.4): the entries of a
/// [MessageWindow] around its anchor. An entry is a message's row id, or a
/// day's date separator (a negative key: see [dayKey]).
///
/// A `CustomScrollView(reverse: true)` shows [older] as its centre sliver,
/// growing up from the anchor, and [newer] below it, growing down. Older
/// pages go at the end of [older] and newer pages and new messages at the
/// end of [newer], so no entry that is laid out changes its index, and
/// nothing on screen moves when they come.
@immutable
final class ThreadLayout {
  ThreadLayout._(this.older, this.newer);

  /// Nothing loaded.
  static final ThreadLayout empty = ThreadLayout._(const [], const []);

  /// The centre sliver: the entries above the anchor, newest first.
  final List<int> older;

  /// Below the centre: the entries from the anchor on, oldest first.
  final List<int> newer;

  late final Map<int, int> _olderIndex = {
    for (final (index, key) in older.indexed) key: index,
  };
  late final Map<int, int> _newerIndex = {
    for (final (index, key) in newer.indexed) key: index,
  };

  /// Whether an entry is a day's date separator rather than a message.
  static bool isDay(int key) => key < 0;

  /// The key of the separator of [day], a local calendar day.
  static int dayKey(DateTime day) =>
      -(day.year * 10000 + day.month * 100 + day.day);

  /// The local calendar day of a separator's key.
  static DateTime dayOf(int key) {
    final value = -key;
    return DateTime(value ~/ 10000, value ~/ 100 % 100, value % 100);
  }

  /// The index of [key] in [older], for the sliver's
  /// `findChildIndexCallback`.
  int? olderIndexOf(int key) => _olderIndex[key];

  /// The index of [key] in [newer].
  int? newerIndexOf(int key) => _newerIndex[key];
}

/// One page as the core sent it, and the live messages added to it, with
/// the cursors at its ends: where the window pages on from once the pages
/// past it are dropped.
final class _Page {
  _Page(this.items, this.older, this.newer);

  final List<MessageDto> items;
  final Cursor? older;
  final Cursor? newer;
}

/// The local calendar day of [message].
DateTime _dayOf(MessageDto message) {
  final time = DateTime.fromMillisecondsSinceEpoch(message.ts * 1000);
  return DateTime(time.year, time.month, time.day);
}

/// Whether [a] sorts before [b] in the chat: by time, then by row id. The
/// store sorts by `(ts, ord, pk)`; the DTO has no `ord`, which only orders
/// history stored under messages of its own second.
bool _sortsBefore(MessageDto a, MessageDto b) =>
    a.ts < b.ts || (a.ts == b.ts && a.pk < b.pk);

/// The loaded part of one chat's thread (spec M3-10, R2, R3, R9): pages of
/// messages, oldest first, with a cursor at each end, and an anchor between
/// two messages that splits them into the [ThreadLayout]'s two slivers.
///
/// Pure Dart: the controller feeds it pages, live messages and updates, and
/// [trim]s it to [cap] messages with the view's visible range.
class MessageWindow {
  /// An empty window that keeps at most [cap] messages.
  MessageWindow({this.cap = kMessageWindowCap});

  /// The most messages it keeps.
  final int cap;

  final List<_Page> _pages = [];
  final Map<int, MessageDto> _byPk = {};
  bool _loaded = false;
  Cursor? _olderCursor;
  Cursor? _newerCursor;

  /// Whether pages were dropped at that end whose cursor the window doesn't
  /// have: a live page has none. The controller asks for one first.
  bool _olderMissing = false;
  bool _newerMissing = false;

  /// How many messages are above the anchor.
  int _beforeAnchor = 0;

  /// Whether the date separator of the message at the anchor is above the
  /// anchor, in the older sliver, so that the message itself is the first
  /// below it: after a jump and a re-anchor. In the layout the thread
  /// opens with, the first new message's separator goes below.
  bool _anchorDayAbove = false;

  List<MessageDto>? _flat;
  Map<int, int>? _index;
  ThreadLayout _layout = ThreadLayout.empty;

  /// Whether a page came.
  bool get isLoaded => _loaded;

  /// How many messages are loaded.
  int get length => _byPk.length;

  /// Where older messages page from; null once the chat's start is loaded,
  /// or while [olderMissing].
  Cursor? get olderCursor => _olderCursor;

  /// Where newer messages page from; null once the newest is loaded, or
  /// while [newerMissing].
  Cursor? get newerCursor => _newerCursor;

  /// Whether older messages were dropped without a cursor to page back to
  /// them: ask for one around [oldest] first.
  bool get olderMissing => _olderMissing;

  /// Whether newer messages were dropped without a cursor: ask for one
  /// around [newest] first.
  bool get newerMissing => _newerMissing;

  /// Whether the chat's oldest message is loaded.
  bool get reachedOldest => _loaded && _olderCursor == null && !_olderMissing;

  /// Whether the chat's newest message is loaded: new ones go at the end.
  bool get reachedNewest => _loaded && _newerCursor == null && !_newerMissing;

  /// Every loaded message, oldest first.
  List<MessageDto> get messages =>
      _flat ??= [for (final page in _pages) ...page.items];

  /// The loaded message [pk].
  MessageDto? message(int pk) => _byPk[pk];

  /// Whether message [pk] is loaded.
  bool contains(int pk) => _byPk.containsKey(pk);

  /// Where message [pk] is in [messages].
  int? indexOf(int pk) => (_index ??= {
    for (final (index, message) in messages.indexed) message.pk: index,
  })[pk];

  /// The oldest loaded message.
  MessageDto? get oldest => messages.firstOrNull;

  /// The newest loaded message.
  MessageDto? get newest => messages.lastOrNull;

  /// What the slivers show. A new object whenever an entry comes, goes or
  /// moves; the same one while only messages' contents change.
  ThreadLayout get layout => _layout;

  /// Replaces everything with [page]. Without [anchorPk], every message is
  /// above the anchor: the layout a thread opens with, at its newest page.
  /// With it, that message is the first below the anchor, with its date
  /// above: a jump's layout.
  void replace(MessagePage page, {int? anchorPk}) {
    _pages
      ..clear()
      ..add(_Page([...page.items], page.older, page.newer));
    _loaded = true;
    _olderCursor = page.older;
    _newerCursor = page.newer;
    _olderMissing = false;
    _newerMissing = false;
    final at = anchorPk == null
        ? -1
        : page.items.indexWhere((message) => message.pk == anchorPk);
    _beforeAnchor = at < 0 ? page.items.length : at;
    _anchorDayAbove = at >= 0;
    _changed();
  }

  /// Adds [page], older than every loaded message, at the end of the older
  /// sliver. Messages already loaded are left out.
  void addOlder(MessagePage page) {
    final items = _fresh(page.items);
    if (items.isNotEmpty) {
      _pages.insert(0, _Page(items, page.older, page.newer));
      _beforeAnchor += items.length;
    }
    _olderCursor = page.older;
    _olderMissing = false;
    _changed();
  }

  /// Adds [page], newer than every loaded message, at the end of the newer
  /// sliver. Messages already loaded are left out.
  void addNewer(MessagePage page) {
    final items = _fresh(page.items);
    if (items.isNotEmpty) {
      _pages.add(_Page(items, page.older, page.newer));
    }
    _newerCursor = page.newer;
    _newerMissing = false;
    _changed();
  }

  /// Stops being live without dropping anything: newer messages may be
  /// stored that the window doesn't hold, so it pages them in from a cursor
  /// at its newest message (see [newerMissing]) rather than taking them at
  /// the end as they come. For "too many to tell" (spec M3-10, R10).
  void markNewerMissing() {
    if (!reachedNewest) return;
    _newerMissing = true;
  }

  /// Adds new messages, newer than every loaded one, at the end of the
  /// newer sliver: only while [reachedNewest]. A page holds at most
  /// [kLivePageSize] of them, so [trim] can drop them.
  void addLive(List<MessageDto> rows) {
    assert(reachedNewest || !_loaded, 'live messages need the newest page');
    final items = _fresh(rows);
    if (items.isEmpty) return;
    _loaded = true;
    for (final message in items) {
      final last = _pages.lastOrNull;
      if (last == null || last.items.length >= kLivePageSize) {
        _pages.add(_Page([message], null, null));
      } else {
        last.items.add(message);
      }
    }
    _changed();
  }

  /// Adds [row] where it sorts, when that is between two loaded messages: a
  /// message that came late, with an older time. False when it is loaded
  /// already, or sorts outside the loaded range.
  bool insertWithin(MessageDto row) {
    final oldest = this.oldest;
    final newest = this.newest;
    if (contains(row.pk) || oldest == null || newest == null) return false;
    if (!_sortsBefore(oldest, row) || !_sortsBefore(row, newest)) {
      return false;
    }
    var flatIndex = 0;
    for (final page in _pages) {
      final at = page.items.indexWhere((m) => _sortsBefore(row, m));
      if (at < 0) {
        flatIndex += page.items.length;
        continue;
      }
      page.items.insert(at, row);
      flatIndex += at;
      break;
    }
    // The anchor stays on its message.
    if (flatIndex <= _beforeAnchor) _beforeAnchor++;
    _changed();
    return true;
  }

  /// Replaces the loaded messages among [rows] with them, in place. The
  /// layout stays. True when any was loaded.
  bool update(Iterable<MessageDto> rows) {
    var any = false;
    for (final row in rows) {
      if (!contains(row.pk)) continue;
      any = true;
      _byPk[row.pk] = row;
      for (final page in _pages) {
        final at = page.items.indexWhere((m) => m.pk == row.pk);
        if (at >= 0) {
          page.items[at] = row;
          break;
        }
      }
    }
    if (any) _flat = null;
    return any;
  }

  /// Drops whole pages while more than [cap] messages are loaded (R9): from
  /// the end farther from the messages that show, from [firstVisible] to
  /// [lastVisible], never a page that holds one of them. The window keeps
  /// each end's cursor, to load them again.
  ///
  /// A page at an end of the older sliver, or of the newer one, goes as it
  /// is: no entry that stays changes its index. A page on the centre side of
  /// the messages that show (between them and the anchor) would move them,
  /// so first the anchor moves to [anchor], a message that shows: it
  /// becomes the first below the centre, with its date above. The view then
  /// moves its scroll position by the candidate's shift in the same layout
  /// as the new slivers, so it stays where it was. Without a candidate,
  /// those pages stay.
  ///
  /// [keep] is the end a page was just loaded at, toward what shows: no page
  /// goes from there, only from the other end, or none. Else the page the
  /// user pages toward could go as it comes, and come again.
  TrimResult trim({
    required int firstVisible,
    required int lastVisible,
    AnchorCandidate? anchor,
    ThreadEnd? keep,
  }) {
    final a = indexOf(firstVisible);
    final b = indexOf(lastVisible);
    if (a == null || b == null) return const TrimResult();
    var first = a < b ? a : b;
    var last = a < b ? b : a;
    var dropped = 0;
    var reanchored = false;
    var shift = 0.0;
    while (length > cap && _pages.length > 1) {
      final total = length;
      final oldestPage = _pages.first;
      final newestPage = _pages.last;
      final oldestFree =
          oldestPage.items.length <= first && keep != ThreadEnd.oldest;
      final newestFree =
          total - newestPage.items.length > last && keep != ThreadEnd.newest;
      final bool dropOldest;
      if (oldestFree && newestFree) {
        dropOldest = first >= total - 1 - last;
      } else if (oldestFree || newestFree) {
        dropOldest = oldestFree;
      } else {
        break;
      }
      final page = dropOldest ? oldestPage : newestPage;
      final crosses = dropOldest
          ? page.items.length > _beforeAnchor
          : page.items.length > total - _beforeAnchor;
      if (crosses) {
        final at = anchor == null ? null : indexOf(anchor.pk);
        if (reanchored || anchor == null || at == null) break;
        if (at < first || at > last) break;
        _beforeAnchor = at;
        _anchorDayAbove = true;
        reanchored = true;
        shift = anchor.shift;
        continue;
      }
      if (dropOldest) {
        _pages.removeAt(0);
        _beforeAnchor -= page.items.length;
        first -= page.items.length;
        last -= page.items.length;
        _olderCursor = _pages.first.older;
        _olderMissing = _olderCursor == null;
      } else {
        _pages.removeLast();
        _newerCursor = _pages.last.newer;
        _newerMissing = _newerCursor == null;
        // The next message at the anchor is a new one: its date goes
        // below, at the end of the newer sliver.
        if (_beforeAnchor >= total - page.items.length) _anchorDayAbove = false;
      }
      for (final message in page.items) {
        _byPk.remove(message.pk);
      }
      dropped += page.items.length;
      _flat = null;
      _index = null;
    }
    if (dropped > 0 || reanchored) _changed();
    return TrimResult(dropped: dropped, reanchored: reanchored, shift: shift);
  }

  /// [rows] without the messages loaded already, each once.
  List<MessageDto> _fresh(List<MessageDto> rows) {
    final seen = <int>{};
    return [
      for (final row in rows)
        if (!contains(row.pk) && seen.add(row.pk)) row,
    ];
  }

  /// The pages changed: the lookups and the layout follow.
  void _changed() {
    _flat = null;
    _index = null;
    _byPk
      ..clear()
      ..addEntries([
        for (final page in _pages)
          for (final message in page.items) MapEntry(message.pk, message),
      ]);
    _layout = _computeLayout();
  }

  ThreadLayout _computeLayout() {
    final all = messages;
    final entries = <int>[];
    var anchorEntry = -1;
    final oldestKnown = reachedOldest;
    for (final (index, message) in all.indexed) {
      final day = _dayOf(message);
      final startsDay = index == 0
          ? oldestKnown
          : _dayOf(all[index - 1]) != day;
      if (index == _beforeAnchor && !_anchorDayAbove) {
        anchorEntry = entries.length;
      }
      if (startsDay) entries.add(ThreadLayout.dayKey(day));
      if (index == _beforeAnchor && _anchorDayAbove) {
        anchorEntry = entries.length;
      }
      entries.add(message.pk);
    }
    if (anchorEntry < 0) anchorEntry = entries.length;
    return ThreadLayout._(
      List.unmodifiable(entries.sublist(0, anchorEntry).reversed),
      List.unmodifiable(entries.sublist(anchorEntry)),
    );
  }
}
