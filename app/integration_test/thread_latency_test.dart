// From a MessagesChanged to the bubble on screen (spec M3-10, AC7): 200 new
// messages, one at a time, while the thread is at its bottom. Each is
// measured from the event reaching Dart (FakeCoreApi.push) to the end of
// the first frame that lays out its bubble. Run with `just thread-latency`:
// a profile build driven by `flutter drive`; test_driver/spike_driver.dart
// prints p50, p95 and the maximum and writes them to
// app/build/thread-perf/. The bridge's 16 ms coalescing window comes on
// top, before the event reaches Dart.
import 'dart:async';

import 'package:flutter/scheduler.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';

import 'thread_support.dart';

/// How many messages are measured.
const _runs = 200;

/// The [percent] percentile of the sorted [values], by the nearest rank.
double _percentile(List<double> values, int percent) =>
    values[((values.length * percent + 99) ~/ 100 - 1).clamp(
      0,
      values.length - 1,
    )];

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('200 new messages, each from its event to its first frame', (
    tester,
  ) async {
    final core = await openSampleThread(tester, threadSampleHistory(2000));
    final history = core.history[threadSampleChat.chat]!;
    binding.framePolicy = LiveTestWidgetsFlutterBindingFramePolicy.fullyLive;
    final latencies = <double>[];
    for (var i = 0; i < _runs; i++) {
      final last = history.last;
      final message = fakeMessage(
        pk: last.pk + 1,
        ts: last.ts + 1,
        body: 'Message ${i + 1} of $_runs',
        chatId: threadSampleChat.chat.chatId,
      );
      history.add(message);
      final shown = Completer<double>();
      final watch = Stopwatch();
      void check(Duration _) {
        if (shown.isCompleted) return;
        if (messageTop(tester, message.pk) != null) {
          shown.complete(watch.elapsedMicroseconds / 1000);
        } else {
          SchedulerBinding.instance.addPostFrameCallback(check);
        }
      }

      watch.start();
      core.push([
        fakeMessagesChanged(threadSampleChat.chat, [message.pk]),
      ]);
      SchedulerBinding.instance
        ..addPostFrameCallback(check)
        ..scheduleFrame();
      latencies.add(await shown.future.timeout(const Duration(seconds: 5)));
      // The next message comes once this one settled.
      await Future<void>.delayed(const Duration(milliseconds: 50));
    }
    expect(shownMessages(tester).last.pk, history.last.pk);
    final sorted = [...latencies]..sort();
    final p50 = _percentile(sorted, 50);
    final p95 = _percentile(sorted, 95);
    expect(p95, lessThanOrEqualTo(50), reason: 'plan §1: p95 ≤ 50 ms');
    binding.reportData = {
      'thread_latency_report': [
        '| Event to bubble ($_runs runs) | ms |',
        '|---|---:|',
        '| p50 | ${p50.toStringAsFixed(1)} |',
        '| p95 | ${p95.toStringAsFixed(1)} |',
        '| max | ${sorted.last.toStringAsFixed(1)} |',
      ].join('\n'),
      'refresh_rate': tester.view.display.refreshRate,
      'latencies_ms': latencies,
    };
  }, timeout: const Timeout(Duration(minutes: 5)));
}
