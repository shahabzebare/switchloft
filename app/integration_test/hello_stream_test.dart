// End-to-end on a real desktop: the app loads the Rust core, starts it, and
// the counter streamed from Rust passes 100 (spec P0-05, AC6).
// Run with: flutter test integration_test -d macos
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/main.dart' as app;

int ticksOnScreen(WidgetTester tester) {
  final finder = find.byKey(const ValueKey<String>('ticks'));
  if (finder.evaluate().isEmpty) return 0;
  final text = tester.widget<Text>(finder).data ?? '';
  return int.tryParse(text.replaceFirst('Tick ', '')) ?? 0;
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('the counter streamed from Rust passes 100', (tester) async {
    await app.main();
    final deadline = DateTime.now().add(const Duration(seconds: 15));
    var ticks = 0;
    while (ticks <= 100 && DateTime.now().isBefore(deadline)) {
      await Future<void>.delayed(const Duration(milliseconds: 100));
      await tester.pump();
      ticks = ticksOnScreen(tester);
    }
    expect(ticks, greaterThan(100));
  });
}
