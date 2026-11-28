// End-to-end on a real desktop: the app loads the Rust core, starts it, and
// the counter streamed from Rust passes 100 (spec P0-05, AC6).
// Run with: flutter test integration_test -d macos
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/main.dart' as app;

int numberOnScreen(WidgetTester tester, String key) {
  final finder = find.byKey(ValueKey<String>(key));
  if (finder.evaluate().isEmpty) return 0;
  final text = tester.widget<Text>(finder).data ?? '';
  return int.tryParse(RegExp(r'\d+').firstMatch(text)?.group(0) ?? '') ?? 0;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets(
    'the counter streamed from Rust passes 100 at about 60 batches/s',
    (tester) async {
      await app.main();
      final deadline = DateTime.now().add(const Duration(seconds: 15));
      var ticks = 0;
      while (ticks <= 100 && DateTime.now().isBefore(deadline)) {
        await Future<void>.delayed(const Duration(milliseconds: 100));
        await tester.pump();
        ticks = numberOnScreen(tester, 'ticks');
      }
      expect(ticks, greaterThan(100));

      // The rate shown after another full second: about 62 batches/s (one per
      // 16 ms, spec P0-05 AC2). The range allows for a slow machine or runner.
      await Future<void>.delayed(const Duration(milliseconds: 1200));
      await tester.pump();
      final rate = numberOnScreen(tester, 'rate');
      debugPrint('measured: tick $ticks, $rate batches/s');
      expect(rate, inInclusiveRange(30, 70));
    },
  );
}
