// Helpers for the integration tests that drive the real app: the inbox's
// (M3-09) and the thread's (M3-10), with the P0-10 spike's method. Not a
// test file.
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/main.dart' as app;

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
