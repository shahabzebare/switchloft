import 'dart:async';
import 'dart:collection';

import 'package:flutter/foundation.dart';

import '../../src/rust/api/spike.dart';
import 'thread_source.dart';

/// The loaded part of the thread spike's chat (specs P0-10 and P0-11). Dart
/// keeps only the pages it has loaded (plan §5.2).
///
/// The messages are in two lists, one per sliver of the screen's reversed
/// scroll view (see `ThreadSpikeScreen`):
/// - [older], the centre sliver, newest first: it grows up as older pages
///   arrive;
/// - [newer], below the centre, oldest first: it grows down as newer pages
///   or new messages arrive.
///
/// When the screen opens, [older] is the newest page and [newer] is empty
/// (the live layout). After a jump, [newer] starts with the target and
/// [older] holds what came before it. Either way no loaded message ever
/// changes its index, so nothing on screen moves when messages arrive.
class ThreadController extends ChangeNotifier {
  ThreadController(this.source, {this.pageSize = 50, this.radius = 50})
    : assert(pageSize > 0 && pageSize <= maxPage),
      assert(radius >= 0 && radius <= maxPage);

  /// The most messages the Rust spike API returns at once.
  static const int maxPage = 500;

  final ThreadSource source;

  /// Messages per page (P0-10 R3, P0-11 R3).
  final int pageSize;

  /// Messages loaded on each side of a jump target (P0-11 R1).
  final int radius;

  final List<SpikeMessageDto> _older = [];
  final List<SpikeMessageDto> _newer = [];
  Future<void>? _olderInFlight;
  Future<void>? _newerInFlight;
  Future<void>? _jumpInFlight;
  int _jumps = 0;
  bool _reachedOldest = false;
  bool _reachedNewest = true;
  bool _disposed = false;
  Object? _error;
  int _generation = 0;
  int? _target;

  /// The centre sliver: newest first.
  List<SpikeMessageDto> get older => UnmodifiableListView(_older);

  /// Below the centre: oldest first.
  List<SpikeMessageDto> get newer => UnmodifiableListView(_newer);

  /// Every loaded message, newest first.
  List<SpikeMessageDto> get messages => [..._newer.reversed, ..._older];

  /// How many messages are loaded.
  int get length => _older.length + _newer.length;

  /// Changes whenever the lists are replaced (a jump, or back to the
  /// newest page), so the screen lays the thread out afresh.
  int get generation => _generation;

  /// The pk jumped to last, or null in the layout the screen opened with.
  int? get target => _target;

  /// Whether a page or jump request is out.
  bool get loading =>
      _olderInFlight != null || _newerInFlight != null || _jumpInFlight != null;

  bool get loadingOlder => _olderInFlight != null;
  bool get loadingNewer => _newerInFlight != null;

  /// Whether the oldest message has been loaded.
  bool get reachedOldest => _reachedOldest;

  /// Whether the newest message has been loaded.
  bool get reachedNewest => _reachedNewest;

  /// Whether the thread is live (P0-11 R4): the newest message is loaded,
  /// so new messages go at the bottom.
  bool get live => _reachedNewest;

  /// Whether [addMessage] can work out the next pk: only once the newest
  /// message is loaded.
  bool get canAddMessage => _reachedNewest && length > 0;

  /// Why the last request failed. While it is set, pages don't load;
  /// [retry] clears it.
  Object? get error => _error;

  int? get _oldestPk => _older.isNotEmpty
      ? _older.last.pk
      : (_newer.isNotEmpty ? _newer.first.pk : null);

  SpikeMessageDto? get _newest => _newer.isNotEmpty
      ? _newer.last
      : (_older.isNotEmpty ? _older.first : null);

  /// Asks for the next older page, unless one is already out (R3), the
  /// oldest message is loaded, a jump is out, or the last request failed.
  Future<void> loadOlder() {
    if (_olderInFlight case final inFlight?) return inFlight;
    if (_reachedOldest || _blocked) return Future.value();
    final load = _olderInFlight = _loadOlder(_generation);
    notifyListeners(); // after _olderInFlight is set, so listeners see loading
    return load;
  }

  Future<void> _loadOlder(int generation) async {
    try {
      final page = await source.page(beforePk: _oldestPk, limit: pageSize);
      if (_disposed || generation != _generation) return;
      _older.addAll(page);
      if (page.length < pageSize) _reachedOldest = true;
    } catch (error) {
      if (_disposed || generation != _generation) return;
      _error = error;
    } finally {
      if (generation == _generation) {
        _olderInFlight = null;
        if (!_disposed) notifyListeners();
      }
    }
  }

  bool get _blocked => _error != null || _jumpInFlight != null || _disposed;

  /// Asks for the next newer page after a jump (P0-11 R3), unless one is
  /// already out, the newest message is loaded, a jump is out, or the last
  /// request failed.
  Future<void> loadNewer() {
    if (_newerInFlight case final inFlight?) return inFlight;
    if (_reachedNewest || _blocked || _newer.isEmpty) return Future.value();
    final load = _newerInFlight = _loadNewer(_generation);
    notifyListeners();
    return load;
  }

  Future<void> _loadNewer(int generation) async {
    try {
      final page = await source.newer(afterPk: _newer.last.pk, limit: pageSize);
      if (_disposed || generation != _generation) return;
      _newer.addAll(page);
      if (page.length < pageSize) _reachedNewest = true;
    } catch (error) {
      if (_disposed || generation != _generation) return;
      _error = error;
    } finally {
      if (generation == _generation) {
        _newerInFlight = null;
        if (!_disposed) notifyListeners();
      }
    }
  }

  /// Jumps to the message with [pk] (P0-11 R2): loads it with up to
  /// [radius] messages on each side and replaces the loaded lists, so the
  /// screen lays the thread out afresh around it. True when it jumped;
  /// false when it failed (see [error]) or a later jump or [showLatest]
  /// replaced it.
  Future<bool> jumpTo(int pk) => _replace(() async {
    final window = await source.around(pk, radius: radius);
    return () {
      _older
        ..clear()
        ..addAll(window.older);
      _newer
        ..clear()
        ..add(window.target)
        ..addAll(window.newer);
      _reachedOldest = window.reachedOldest;
      _reachedNewest = window.reachedNewest;
      _target = pk;
    };
  });

  /// Goes back to the newest page, in the live layout the screen opened
  /// with (P0-11 R5).
  Future<bool> showLatest() => _replace(() async {
    final page = await source.page(limit: pageSize);
    return () {
      _older
        ..clear()
        ..addAll(page);
      _newer.clear();
      _reachedOldest = page.length < pageSize;
      _reachedNewest = true;
      _target = null;
    };
  });

  /// Runs [fetch], then applies what it returns, unless a later
  /// replacement started meanwhile (the last one wins). Pages that were
  /// out are dropped when they arrive.
  Future<bool> _replace(Future<void Function()> Function() fetch) {
    final jump = ++_jumps;
    _error = null;
    final done = Completer<bool>();
    _jumpInFlight = done.future;
    notifyListeners();
    () async {
      try {
        final apply = await fetch();
        if (_disposed || jump != _jumps) return done.complete(false);
        _generation++;
        _olderInFlight = null;
        _newerInFlight = null;
        apply();
        done.complete(true);
      } catch (error) {
        if (!_disposed && jump == _jumps) _error = error;
        done.complete(false);
      } finally {
        if (jump == _jumps) {
          _jumpInFlight = null;
          if (!_disposed) notifyListeners();
        }
      }
    }();
    return done.future;
  }

  /// Clears the error and loads again.
  Future<void> retry() {
    _error = null;
    return loadOlder();
  }

  /// Adds an own text message at the bottom (the debug button, R5).
  SpikeMessageDto addMessage(String body) {
    final message = draftMessage(body);
    insertNewest(message);
    return message;
  }

  /// An own text message with the next pk, not added yet. Throws a
  /// [StateError] unless [canAddMessage].
  SpikeMessageDto draftMessage(String body) {
    final newest = _newest;
    if (!canAddMessage || newest == null) {
      throw StateError(
        'the newest message is not loaded, so the next pk is '
        'unknown',
      );
    }
    return SpikeMessageDto(
      pk: newest.pk + 1,
      sender: 'me',
      fromMe: true,
      ts: DateTime.now().millisecondsSinceEpoch ~/ 1000,
      body: body,
      kind: SpikeMessageKind.text,
      reply: null,
      mediaPath: null,
      width: null,
      height: null,
      durationMs: null,
    );
  }

  /// Adds [message], newer than every loaded one, at the bottom.
  void insertNewest(SpikeMessageDto message) {
    assert(_reachedNewest);
    assert(_newest == null || message.pk > _newest!.pk);
    _newer.add(message);
    notifyListeners();
  }

  /// The index in [older] of the message with [pk], or null. For the
  /// centre sliver's `findChildIndexCallback` (R2).
  int? olderIndexOf(int pk) => _search(_older, pk, descending: true);

  /// The index in [newer] of the message with [pk], or null.
  int? newerIndexOf(int pk) => _search(_newer, pk, descending: false);

  static int? _search(
    List<SpikeMessageDto> list,
    int pk, {
    required bool descending,
  }) {
    var low = 0;
    var high = list.length - 1;
    while (low <= high) {
      final mid = (low + high) >> 1;
      final value = list[mid].pk;
      if (value == pk) return mid;
      if ((value > pk) == descending) {
        low = mid + 1;
      } else {
        high = mid - 1;
      }
    }
    return null;
  }

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }
}
