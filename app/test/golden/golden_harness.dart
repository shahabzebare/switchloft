// The golden harness (spec M1-18, R7 and R8; plan §9): `goldenMatrix`
// renders a widget in light and dark, English left to right and Arabic
// right to left, with the app's real fonts, and compares each variant with
// goldens/<name>_<variant>.png next to the test.
//
// Golden tests live in this folder, so that flutter_test_config.dart loads
// the fonts for them and their images land in test/golden/goldens/. They
// are tagged `golden` and run on Linux only: text renders differently on
// each OS. Never make them on macOS or Windows. CI's Linux job compares
// them; to make them, run CI by hand with update_goldens (see
// .github/workflows/ci.yml).
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';

/// The four variants of every golden.
enum GoldenVariant {
  /// Light, left to right, English.
  lightLtr('light_ltr', Brightness.light, Locale('en')),

  /// Light, right to left, Arabic.
  lightRtl('light_rtl', Brightness.light, Locale('ar')),

  /// Dark, left to right, English.
  darkLtr('dark_ltr', Brightness.dark, Locale('en')),

  /// Dark, right to left, Arabic.
  darkRtl('dark_rtl', Brightness.dark, Locale('ar'));

  const GoldenVariant(this.id, this.brightness, this.locale);

  /// Its part of the file name.
  final String id;

  /// Its theme.
  final Brightness brightness;

  /// Its language, which sets the direction.
  final Locale locale;
}

/// The golden file of [name] in [variant], relative to the test.
String goldenFile(String name, GoldenVariant variant) =>
    'goldens/${name}_${variant.id}.png';

/// The key of what a golden captures: the widget under test.
const goldenKey = ValueKey('golden');

/// Shows [child] as the app would in [variant]: its theme, its language and
/// direction, and the app's localizations, inside a Material.
class GoldenFrame extends StatelessWidget {
  /// A frame for [child].
  const GoldenFrame({super.key, required this.variant, required this.child});

  /// The variant.
  final GoldenVariant variant;

  /// What it shows.
  final Widget child;

  @override
  Widget build(BuildContext context) => MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: switchloftTheme(variant.brightness),
    locale: variant.locale,
    localizationsDelegates: appLocalizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    home: RepaintBoundary(
      key: goldenKey,
      // A Material, as in a Scaffold: without one, text gets the
      // yellow-underlined fallback style.
      child: Material(child: child),
    ),
  );
}

/// Loads every font in the app's font manifest (pubspec.yaml's fonts from
/// assets/fonts/, and Material's icons), so goldens draw with them and not
/// with the test font, whose glyphs are boxes. flutter_test_config.dart
/// calls it before the tests in this folder.
Future<void> loadAppFonts() async {
  final manifest =
      jsonDecode(await rootBundle.loadString('FontManifest.json')) as List;
  for (final entry in manifest.cast<Map<String, Object?>>()) {
    final loader = FontLoader(entry['family']! as String);
    for (final font in (entry['fonts']! as List).cast<Map<String, Object?>>()) {
      loader.addFont(rootBundle.load(font['asset']! as String));
    }
    await loader.load();
  }
}

/// Golden tests of [builder]'s widget in every [GoldenVariant], in a
/// [size] window at a device pixel ratio of 1. Each is compared with
/// [goldenFile] for [name]. When [act] is given, it runs once the widget
/// has settled, for example to type into a field or tap a button, and the
/// golden is taken when that has settled too.
///
/// The tests are tagged `golden` and skipped on any OS but Linux. They run
/// as a Linux desktop, as the app does there. A focused text field shows
/// its cursor all the time, so it never blinks into a golden.
void goldenMatrix(
  String name,
  WidgetBuilder builder, {
  Size size = const Size(800, 600),
  Future<void> Function(WidgetTester tester)? act,
}) {
  for (final variant in GoldenVariant.values) {
    testWidgets(
      '$name, ${variant.id}',
      (tester) async {
        tester.view.physicalSize = size;
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        EditableText.debugDeterministicCursor = true;
        try {
          await tester.pumpWidget(
            GoldenFrame(
              variant: variant,
              child: Builder(builder: builder),
            ),
          );
          await tester.pumpAndSettle();
          if (act != null) {
            await act(tester);
            await tester.pumpAndSettle();
          }
          await expectLater(
            find.byKey(goldenKey),
            matchesGoldenFile(goldenFile(name, variant)),
          );
        } finally {
          debugDefaultTargetPlatformOverride = null;
          EditableText.debugDeterministicCursor = false;
        }
      },
      tags: const ['golden'],
      skip: !Platform.isLinux,
    );
  }
}
