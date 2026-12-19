@Tags(['golden'])
@TestOn('linux')
library;

import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';

import '../support/switchloft_app.dart';

// M1-17 (#37): the shell, opened on the inbox placeholder, with the line
// about the core at its bottom, in a new window's size, light and dark, on a
// FakeCoreApi. They replace M1-16's home screen goldens. Made and compared on
// Linux only, like rtl_bubbles_test.dart: CI's Linux job compares them, and
// `spike-builds.yml` makes them (--update-goldens). No RTL yet: localization
// and the golden harness come with #38.

/// The app's fonts (pubspec.yaml) that the shell uses.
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

/// The rail's icons. `flutter test` copies the font here; without it, the
/// test font draws each icon as a box.
const _iconFont = 'build/unit_test_assets/fonts/MaterialIcons-Regular.otf';

Future<void> _loadFonts() async {
  Future<ByteData> read(String path) async =>
      ByteData.sublistView(File(path).readAsBytesSync());
  for (final MapEntry(key: family, value: files) in _fonts.entries) {
    final loader = FontLoader(family);
    for (final file in files) {
      loader.addFont(read('assets/fonts/$file'));
    }
    await loader.load();
  }
  await (FontLoader('MaterialIcons')..addFont(read(_iconFont))).load();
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
    for (final mode in [ThemeMode.light, ThemeMode.dark]) {
      final name = '${mode.name}_$state';
      testWidgets('the shell, $name', (tester) async {
        // As runSwitchloft starts it, without the Spikes entry of debug
        // builds.
        final container = await pumpSwitchloft(
          tester,
          core: newCore(),
          startError: startError,
        );
        container.read(themeModeProvider.notifier).set(mode);
        await tester.pumpAndSettle();
        await expectLater(
          find.byType(AppShell),
          matchesGoldenFile('app_shell/$name.png'),
        );
      });
    }
  }
}
