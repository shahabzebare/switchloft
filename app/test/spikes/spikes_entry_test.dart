import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/spikes/spike_flags.dart';

import '../support/switchloft_app.dart';

void main() {
  group('the Spikes entry (R10)', () {
    test('shows in debug builds and in builds with SPIKES=1', () {
      expect(spikesEnabled(debug: true, define: ''), isTrue);
      expect(spikesEnabled(debug: false, define: '1'), isTrue);
      expect(spikesEnabled(debug: false, define: ''), isFalse);
      expect(spikesEnabled(debug: false, define: '0'), isFalse);
    });

    test('showSpikesProvider says what spikesEnabled says', () {
      final container = ProviderContainer();
      addTearDown(container.dispose);
      expect(container.read(showSpikesProvider), spikesEnabled());
    });

    testWidgets('the inbox placeholder opens the list of spikes, with the '
        'emoji flags spike and no thread spike, over the whole window', (
      tester,
    ) async {
      await pumpSwitchloft(tester, showSpikes: true);
      await tester.tap(find.byKey(const ValueKey('spikes')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('spike-emoji-flags')), findsOneWidget);
      expect(find.byKey(const ValueKey('spike-thread')), findsNothing);
      expect(
        find.byType(AppShell),
        findsNothing,
        reason: 'it covers the shell',
      );
    });

    testWidgets('is hidden when spikes are off', (tester) async {
      await pumpSwitchloft(tester);
      expect(find.byKey(const ValueKey('spikes')), findsNothing);
    });
  });
}
