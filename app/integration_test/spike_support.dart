// Helpers for the thread spike's integration tests (P0-10, P0-11). Not a
// test file.
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/main.dart' as app;
import 'package:switchloft/spikes/thread/bubbles.dart';
import 'package:switchloft/spikes/thread/thread_source.dart';
import 'package:switchloft/src/rust/api/spike.dart';

import 'temporary_config.dart';

/// Starts the real app (Rust core, 1280×800 window) with folders of its own.
/// `runApp` attaches its widget in a timer, so wait for that before a test
/// replaces it with `pumpWidget`.
Future<void> startApp(WidgetTester tester) async {
  await app.runSwitchloft(config: await temporaryConfig());
  await Future<void>.delayed(const Duration(milliseconds: 200));
  await tester.pump();
}

/// Pumps until [done] is true, waiting in real time between frames: bridge
/// calls finish on real threads.
Future<void> pumpUntil(
  WidgetTester tester,
  bool Function() done, {
  Duration timeout = const Duration(seconds: 20),
}) async {
  final deadline = DateTime.now().add(timeout);
  while (!done()) {
    if (DateTime.now().isAfter(deadline)) {
      fail('timed out after $timeout');
    }
    await Future<void>.delayed(const Duration(milliseconds: 10));
    await tester.pump();
  }
}

/// Pumps frames for [time] in real time, for example to let a page
/// transition finish before tapping something on the new page.
Future<void> pumpFor(
  WidgetTester tester, [
  Duration time = const Duration(seconds: 1),
]) async {
  final end = DateTime.now().add(time);
  while (DateTime.now().isBefore(end)) {
    await Future<void>.delayed(const Duration(milliseconds: 16));
    await tester.pump();
  }
}

/// The top-left corner of every bubble on screen, by pk.
Map<int, Offset> bubblesOnScreen(WidgetTester tester) => {
  for (final element in find.byType(MessageBubble).evaluate())
    if (element.widget.key case final ValueKey<int> key)
      key.value: tester.getTopLeft(find.byKey(key)),
};

/// Holds each older page (and each newer one) from [inner] until the test
/// calls [release], so the test can look at the screen while a request is
/// out. The first page and jumps aren't held.
class GatedSource implements ThreadSource {
  GatedSource(this.inner);

  final ThreadSource inner;
  Completer<void>? _gate;

  /// Whether a page is waiting for [release].
  bool get holding => _gate != null;

  void release() {
    final gate = _gate;
    _gate = null;
    gate?.complete();
  }

  @override
  Future<List<SpikeMessageDto>> page({
    int? beforePk,
    required int limit,
  }) async {
    final result = await inner.page(beforePk: beforePk, limit: limit);
    if (beforePk != null) await _hold();
    return result;
  }

  Future<void> _hold() {
    final gate = _gate = Completer<void>();
    return gate.future;
  }

  @override
  Future<List<SpikeMessageDto>> newer({
    required int afterPk,
    required int limit,
  }) async {
    final result = await inner.newer(afterPk: afterPk, limit: limit);
    await _hold();
    return result;
  }

  @override
  Future<SpikeWindow> around(int pk, {required int radius}) =>
      inner.around(pk, radius: radius);

  @override
  Future<int?> firstPkOnOrAfter(int ts) => inner.firstPkOnOrAfter(ts);

  @override
  Future<int> messageCount() => inner.messageCount();
}

/// A fixed page of sample messages, newest first, for screenshots. Nothing
/// to jump to.
class SampleSource implements ThreadSource {
  SampleSource(this.messages);

  final List<SpikeMessageDto> messages;

  @override
  Future<List<SpikeMessageDto>> page({int? beforePk, required int limit}) =>
      Future.value(beforePk == null ? messages : const []);

  @override
  Future<List<SpikeMessageDto>> newer({
    required int afterPk,
    required int limit,
  }) => Future.value(const []);

  @override
  Future<SpikeWindow> around(int pk, {required int radius}) =>
      Future.error(StateError('the samples have nothing to jump to'));

  @override
  Future<int?> firstPkOnOrAfter(int ts) => Future.value();

  @override
  Future<int> messageCount() => Future.value(messages.length);
}
