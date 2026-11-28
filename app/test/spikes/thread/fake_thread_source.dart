import 'dart:async';
import 'dart:math' as math;

import 'package:switchloft/spikes/thread/thread_source.dart';
import 'package:switchloft/src/rust/api/spike.dart';

/// A text message for tests. Every fourth one wraps onto several lines, so
/// bubbles have different heights.
SpikeMessageDto textMessage(int pk, {String? body, bool? fromMe}) =>
    SpikeMessageDto(
      pk: pk,
      sender: '2222222220${pk % 5}@c.us',
      fromMe: fromMe ?? pk % 3 == 0,
      ts: 1735603200 + pk * 60,
      body:
          body ??
          (pk % 4 == 0
              ? 'Message $pk is a longer one that wraps onto a second and '
                    'maybe a third line in a narrow window'
              : 'Message $pk'),
      kind: SpikeMessageKind.text,
      reply: null,
      mediaPath: null,
      width: null,
      height: null,
      durationMs: null,
    );

/// A [ThreadSource] over [count] generated messages, pks 1 to [count].
///
/// With [manual], each request waits until the test calls [completeNext].
class FakeThreadSource implements ThreadSource {
  FakeThreadSource(this.count, {this.manual = false});

  final int count;
  final bool manual;

  /// Every request, as `(beforePk, limit)`.
  final List<(int?, int)> requests = [];

  final List<(Completer<List<SpikeMessageDto>>, List<SpikeMessageDto>)>
  _waiting = [];

  /// Requests that haven't been answered yet (manual mode).
  int get waiting => _waiting.length;

  /// When set, the next request fails with this error.
  Object? failNext;

  @override
  Future<List<SpikeMessageDto>> page({int? beforePk, required int limit}) {
    requests.add((beforePk, limit));
    final error = failNext;
    if (error != null) {
      failNext = null;
      return Future.error(error);
    }
    final end = beforePk == null ? count : math.min(beforePk - 1, count);
    final start = math.max(0, end - limit);
    final result = [for (var pk = end; pk > start; pk--) textMessage(pk)];
    if (!manual) return Future.value(result);
    final completer = Completer<List<SpikeMessageDto>>();
    _waiting.add((completer, result));
    return completer.future;
  }

  /// Answers the oldest waiting request.
  void completeNext() {
    final (completer, result) = _waiting.removeAt(0);
    completer.complete(result);
  }
}
