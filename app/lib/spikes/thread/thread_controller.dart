import 'dart:collection';

import 'package:flutter/foundation.dart';

import '../../src/rust/api/spike.dart';
import 'thread_source.dart';

/// The loaded part of the thread spike's chat (spec P0-10). Dart keeps only
/// the pages it has loaded (plan §5.2).
///
/// Messages are newest first, so index 0 is the bottom of the reversed list:
/// new messages go in at 0 and older pages go on the end.
class ThreadController extends ChangeNotifier {
  ThreadController(this.source, {this.pageSize = 50});

  final ThreadSource source;

  /// Messages per request (R3).
  final int pageSize;

  final List<SpikeMessageDto> _messages = [];
  int _newCount = 0;
  Future<void>? _inFlight;
  bool _reachedOldest = false;
  bool _disposed = false;
  Object? _error;

  /// The loaded messages, newest first. Pks strictly decrease.
  List<SpikeMessageDto> get messages => UnmodifiableListView(_messages);

  /// How many of [messages] (the first ones) were added after the history
  /// was loaded. The screen shows them in their own sliver below the
  /// history, so adding one never changes another item's index.
  int get newCount => _newCount;

  /// Whether [addMessage] can work out the next pk: only once some history
  /// is loaded. (Before that, pk 1 would break the strictly decreasing pks
  /// that [indexOfPk] relies on.)
  bool get canAddMessage => _messages.isNotEmpty;

  /// Whether a page request is out.
  bool get loading => _inFlight != null;

  /// Whether the oldest message has been loaded.
  bool get reachedOldest => _reachedOldest;

  /// Why the last page failed. While it is set, [loadOlder] does nothing;
  /// [retry] clears it.
  Object? get error => _error;

  /// Asks for the next older page, unless one is already out (R3), the
  /// oldest message is loaded, or the last page failed.
  Future<void> loadOlder() {
    if (_inFlight case final inFlight?) return inFlight;
    if (_reachedOldest || _error != null || _disposed) return Future.value();
    final load = _inFlight = _load();
    notifyListeners(); // after _inFlight is set, so listeners see loading
    return load;
  }

  /// Clears the error and loads again.
  Future<void> retry() {
    _error = null;
    return loadOlder();
  }

  Future<void> _load() async {
    try {
      final page = await source.page(
        beforePk: _messages.isEmpty ? null : _messages.last.pk,
        limit: pageSize,
      );
      if (_disposed) return;
      _messages.addAll(page);
      if (page.length < pageSize) _reachedOldest = true;
    } catch (error) {
      if (_disposed) return;
      _error = error;
    } finally {
      _inFlight = null;
      if (!_disposed) notifyListeners();
    }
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
    if (!canAddMessage) {
      throw StateError('no history loaded yet, so the next pk is unknown');
    }
    return SpikeMessageDto(
      pk: _messages.first.pk + 1,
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
    assert(_messages.isEmpty || message.pk > _messages.first.pk);
    _messages.insert(0, message);
    _newCount++;
    notifyListeners();
  }

  /// The index of the message with [pk], or null when it isn't loaded. For
  /// the list's `findChildIndexCallback` (R2).
  int? indexOfPk(int pk) {
    var low = 0;
    var high = _messages.length - 1;
    while (low <= high) {
      final mid = (low + high) >> 1;
      final value = _messages[mid].pk;
      if (value == pk) return mid;
      if (value > pk) {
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
