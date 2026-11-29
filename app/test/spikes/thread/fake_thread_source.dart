import 'dart:async';
import 'dart:math' as math;

import 'package:switchloft/spikes/thread/thread_source.dart';
import 'package:switchloft/src/rust/api/spike.dart';

/// The timestamp of pk 0 in [textMessage]: messages are one minute apart.
const int fakeEpoch = 1735603200;

/// A text message for tests. Every fourth one wraps onto several lines, so
/// bubbles have different heights. With [quotes], it replies to that pk.
SpikeMessageDto textMessage(
  int pk, {
  String? body,
  bool? fromMe,
  int? quotes,
}) => SpikeMessageDto(
  pk: pk,
  sender: '2222222220${pk % 5}@c.us',
  fromMe: fromMe ?? pk % 3 == 0,
  ts: fakeEpoch + pk * 60,
  body:
      body ??
      (pk % 4 == 0
          ? 'Message $pk is a longer one that wraps onto a second and '
                'maybe a third line in a narrow window'
          : 'Message $pk'),
  kind: SpikeMessageKind.text,
  reply: quotes == null
      ? null
      : SpikeReplyDto(
          pk: quotes,
          sender: '2222222220${quotes % 5}@c.us',
          body: 'Message $quotes',
          hasMedia: false,
        ),
  mediaPath: null,
  width: null,
  height: null,
  durationMs: null,
);

/// What a [FakeThreadSource] request asked for.
enum FakeRequest { page, newer, around }

/// A [ThreadSource] over [count] generated messages, pks 1 to [count], one
/// a minute from [fakeEpoch]. [quotes] maps a pk to the pk it replies to.
///
/// With [manual], each request waits until the test calls [completeNext].
class FakeThreadSource implements ThreadSource {
  FakeThreadSource(this.count, {this.manual = false, this.quotes = const {}});

  final int count;
  final bool manual;
  final Map<int, int> quotes;

  /// Every older-page request, as `(beforePk, limit)`.
  final List<(int?, int)> requests = [];

  /// Every newer-page request, as `(afterPk, limit)`.
  final List<(int, int)> newerRequests = [];

  /// Every jump, as `(pk, radius)`.
  final List<(int, int)> aroundRequests = [];

  final List<(FakeRequest, void Function())> _waiting = [];

  /// Requests that haven't been answered yet (manual mode).
  int get waiting => _waiting.length;

  /// What the waiting requests asked for, oldest first.
  List<FakeRequest> get waitingKinds => [
    for (final (kind, _) in _waiting) kind,
  ];

  /// When set, the next request fails with this error.
  Object? failNext;

  SpikeMessageDto message(int pk) => textMessage(pk, quotes: quotes[pk]);

  List<SpikeMessageDto> _range(int from, int to) => [
    for (var pk = from; pk <= to; pk++) message(pk),
  ];

  Future<T> _answer<T>(FakeRequest kind, T Function() result) {
    final error = failNext;
    if (error != null) {
      failNext = null;
      return Future.error(error);
    }
    if (!manual) return Future.value(result());
    final completer = Completer<T>();
    _waiting.add((kind, () => completer.complete(result())));
    return completer.future;
  }

  @override
  Future<List<SpikeMessageDto>> page({int? beforePk, required int limit}) {
    requests.add((beforePk, limit));
    return _answer(FakeRequest.page, () {
      final end = beforePk == null ? count : math.min(beforePk - 1, count);
      final start = math.max(0, end - limit);
      return _range(start + 1, end).reversed.toList();
    });
  }

  @override
  Future<List<SpikeMessageDto>> newer({
    required int afterPk,
    required int limit,
  }) {
    newerRequests.add((afterPk, limit));
    return _answer(FakeRequest.newer, () {
      final start = math.max(afterPk, 0) + 1;
      return _range(start, math.min(count, start + limit - 1));
    });
  }

  @override
  Future<SpikeWindow> around(int pk, {required int radius}) {
    aroundRequests.add((pk, radius));
    if (pk < 1 || pk > count) {
      return _answer(FakeRequest.around, () => throw StateError('no pk $pk'));
    }
    return _answer(FakeRequest.around, () {
      final oldest = math.max(1, pk - radius);
      final newest = math.min(count, pk + radius);
      return SpikeWindow(
        target: message(pk),
        older: _range(oldest, pk - 1).reversed.toList(),
        newer: _range(pk + 1, newest),
        reachedOldest: oldest == 1,
        reachedNewest: newest == count,
      );
    });
  }

  @override
  Future<int?> firstPkOnOrAfter(int ts) {
    // pk p was sent at fakeEpoch + 60 p.
    final pk = math.max(1, ((ts - fakeEpoch) / 60).ceil());
    return Future.value(pk <= count ? pk : null);
  }

  @override
  Future<int> messageCount() => Future.value(count);

  /// Answers the oldest waiting request, or the oldest of [kind].
  void completeNext([FakeRequest? kind]) {
    final index = kind == null
        ? 0
        : _waiting.indexWhere((waiting) => waiting.$1 == kind);
    if (index < 0) throw StateError('no $kind request is waiting');
    _waiting.removeAt(index).$2();
  }
}
