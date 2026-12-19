import 'dart:io';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/spikes/fixture_dir.dart';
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

    testWidgets('the inbox placeholder opens a list with the thread spike, '
        'over the whole window', (tester) async {
      await pumpSwitchloft(tester, showSpikes: true);
      await tester.tap(find.byKey(const ValueKey('spikes')));
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('spike-thread')), findsOneWidget);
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

    test('a folder that exists but can\'t be read is skipped (the macOS '
        'sandbox lets the app see the repo but not read it)', () {
      final dir = Directory.systemTemp.createTempSync('fixture-');
      addTearDown(() => dir.deleteSync(recursive: true));
      final messages = File('${dir.path}/messages.jsonl')
        ..writeAsStringSync('{}');
      Process.runSync('chmod', ['000', messages.path]);
      addTearDown(() => Process.runSync('chmod', ['644', messages.path]));
      expect(messages.existsSync(), isTrue);
      expect(
        findFixtureDir(define: dir.path, executable: '/nowhere/switchloft'),
        isNull,
      );
    }, testOn: 'mac-os || linux');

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
