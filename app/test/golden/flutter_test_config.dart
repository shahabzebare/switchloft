// Runs before every test file in test/golden/ (spec M1-18, R7): loads the
// app's fonts, so goldens draw with Inter, Noto Sans Arabic and the others
// instead of the test font.
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';

import 'golden_harness.dart';

Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  TestWidgetsFlutterBinding.ensureInitialized();
  await loadAppFonts();
  await testMain();
}
