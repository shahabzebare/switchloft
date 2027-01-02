// Diagnostics' "Save as file" (spec M5-05, R6): this build saves through
// the system's save dialog, `file_selector`, not through nothing.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/features/settings/data/report_saver.dart';

void main() {
  test('the report is saved through the save dialog', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    expect(container.read(reportSaverProvider), same(saveWithDialog));
  });
}
