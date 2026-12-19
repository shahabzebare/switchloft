// The golden harness (spec M1-18, R7). Stub.
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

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

  /// Its language.
  final Locale locale;
}

/// The golden file of [name] in [variant].
String goldenFile(String name, GoldenVariant variant) =>
    'goldens/${name}_${variant.id}.png';

/// What a golden captures.
const goldenKey = ValueKey('golden');

/// Shows [child] in [variant]. Stub.
class GoldenFrame extends StatelessWidget {
  /// A frame.
  const GoldenFrame({super.key, required this.variant, required this.child});

  /// The variant.
  final GoldenVariant variant;

  /// What it shows.
  final Widget child;

  @override
  Widget build(BuildContext context) => MaterialApp(
    home: RepaintBoundary(key: goldenKey, child: child),
  );
}

/// The app's fonts. Stub.
Future<void> loadAppFonts() async {}

/// Golden tests of [builder]'s widget in every [GoldenVariant]. Stub.
void goldenMatrix(
  String name,
  WidgetBuilder builder, {
  Size size = const Size(800, 600),
}) {
  for (final variant in GoldenVariant.values) {
    testWidgets('$name, ${variant.id}', (tester) async {
      await tester.pumpWidget(
        GoldenFrame(
          variant: variant,
          child: Builder(builder: builder),
        ),
      );
      await expectLater(
        find.byKey(goldenKey),
        matchesGoldenFile(goldenFile(name, variant)),
      );
    }, skip: !Platform.isLinux);
  }
}
