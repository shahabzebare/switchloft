@Tags(['golden'])
@TestOn('linux')
library;

import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/window.dart';

// M1-16 (#36): the placeholder home screen with its line about the core, in
// a new window's size, light and dark, on a FakeCoreApi. These are the PR's
// screenshots. Made and compared on Linux only, like rtl_bubbles_test.dart:
// CI's Linux job compares them, and `spike-builds.yml` makes them
// (--update-goldens). No RTL: the line is hard-coded English until M1-18.

/// The app's fonts (pubspec.yaml) that this screen uses.
const _fonts = {
  'Inter': [
    'Inter/Inter-Regular.ttf',
    'Inter/Inter-Medium.ttf',
    'Inter/Inter-SemiBold.ttf',
    'Inter/Inter-Bold.ttf',
  ],
  'NotoSansArabic': [
    'NotoSansArabic/NotoSansArabic-Regular.ttf',
    'NotoSansArabic/NotoSansArabic-Medium.ttf',
    'NotoSansArabic/NotoSansArabic-Bold.ttf',
  ],
  'JetBrainsMono': ['JetBrainsMono/JetBrainsMono-Regular.ttf'],
  'BricolageGrotesque': ['BricolageGrotesque/BricolageGrotesque-ExtraBold.ttf'],
};

Future<void> _loadFonts() async {
  for (final MapEntry(key: family, value: files) in _fonts.entries) {
    final loader = FontLoader(family);
    for (final file in files) {
      final bytes = File('assets/fonts/$file').readAsBytesSync();
      loader.addFont(Future.value(ByteData.sublistView(bytes)));
    }
    await loader.load();
  }
}

/// Each state of the line: a new core that gives it, and why it didn't start.
final _states = <String, (CoreApi Function(), BridgeError?)>{
  'ready': (
    () => FakeCoreApi(
      servers: [
        fakeServer(),
        fakeServer(id: 'server-2', name: 'Home'),
      ],
    ),
    null,
  ),
  'error': (
    FakeCoreApi.new,
    const BridgeError(code: ErrorCode.store, message: 'database is locked'),
  ),
};

void main() {
  setUpAll(_loadFonts);

  for (final MapEntry(key: state, value: (newCore, startError))
      in _states.entries) {
    for (final brightness in Brightness.values) {
      final name = '${brightness.name}_$state';
      testWidgets('the home screen, $name', (tester) async {
        tester.view.physicalSize = kDefaultWindowSize;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        // As in SwitchloftApp, without the Spikes entry of debug builds.
        await tester.pumpWidget(
          MaterialApp(
            debugShowCheckedModeBanner: false,
            theme: switchloftTheme(brightness),
            home: PlaceholderHome(
              core: newCore(),
              startError: startError,
              showSpikes: false,
            ),
          ),
        );
        // The list of servers comes back.
        await tester.pump();
        await expectLater(
          find.byType(PlaceholderHome),
          matchesGoldenFile('home_screen/$name.png'),
        );
      });
    }
  }
}
