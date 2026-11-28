import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/spikes/fixture_dir.dart';
import 'package:switchloft/spikes/spike_flags.dart';

void main() {
  group('the Spikes entry (R10)', () {
    test('shows in debug builds and in builds with SPIKES=1', () {
      expect(spikesEnabled(debug: true, define: ''), isTrue);
      expect(spikesEnabled(debug: false, define: '1'), isTrue);
      expect(spikesEnabled(debug: false, define: ''), isFalse);
      expect(spikesEnabled(debug: false, define: '0'), isFalse);
    });

    testWidgets('the placeholder home opens a list with the thread spike', (
      tester,
    ) async {
      await tester.pumpWidget(const SwitchloftApp());
      await tester.tap(find.byKey(const ValueKey('spikes')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('spike-thread')), findsOneWidget);
    });

    testWidgets('is hidden when spikes are off', (tester) async {
      await tester.pumpWidget(
        const MaterialApp(home: PlaceholderHome(showSpikes: false)),
      );
      expect(find.byKey(const ValueKey('spikes')), findsNothing);
    });
  });

  group('the fixture folder', () {
    const tenk = 'spike-data/fixtures/generated/tenk';

    test('the dart-define wins when it has messages.jsonl', () {
      expect(
        findFixtureDir(
          define: '/fx/tenk',
          executable: '/app/switchloft',
          exists: (path) => path == '/fx/tenk/messages.jsonl',
        ),
        '/fx/tenk',
      );
    });

    test('falls back to spike-data next to the executable', () {
      expect(
        findFixtureDir(
          define: '/hidden/by/the/sandbox',
          executable: '/opt/switchloft/switchloft',
          exists: (path) => path == '/opt/switchloft/$tenk/messages.jsonl',
        ),
        '/opt/switchloft/$tenk',
      );
    });

    test('on Windows, uses the executable folder with backslashes', () {
      expect(
        findFixtureDir(
          define: '',
          executable: r'C:\Switchloft\switchloft.exe',
          exists: (path) => path == r'C:\Switchloft\spike-data\fixtures\generated\tenk\messages.jsonl',
        ),
        r'C:\Switchloft\spike-data\fixtures\generated\tenk',
      );
    });

    test('on macOS, looks in the app bundle Resources', () {
      const app = '/x/Switchloft.app/Contents';
      expect(
        findFixtureDir(
          define: '',
          executable: '$app/MacOS/Switchloft',
          exists: (path) => path == '$app/Resources/$tenk/messages.jsonl',
        ),
        '$app/Resources/$tenk',
      );
    });

    test('nothing found gives null', () {
      expect(
        findFixtureDir(
          define: '/nope',
          executable: '/app/switchloft',
          exists: (_) => false,
        ),
        isNull,
      );
    });
  });
}
