// Runs before every test file in test/golden/. Stub (spec M1-18, R7).
import 'dart:async';

Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  await testMain();
}
