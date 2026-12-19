// The two ThemeData objects, built from the tokens and the bundled fonts
// (spec M1-17, R5 and R6).
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';

void main() {
  for (final brightness in Brightness.values) {
    final colors = SwitchloftColors.of(brightness);

    group('the ${brightness.name} theme', () {
      final theme = switchloftTheme(brightness);

      test('carries its palette and is built from it (R5)', () {
        expect(theme.brightness, brightness);
        expect(theme.extension<SwitchloftColors>(), colors);
        expect(theme.scaffoldBackgroundColor, colors.bg);
        final scheme = theme.colorScheme;
        expect(scheme.brightness, brightness);
        expect(scheme.primary, colors.accent);
        expect(scheme.onPrimary, colors.onAccent);
        expect(scheme.surface, colors.surface);
        expect(scheme.onSurface, colors.ink);
        expect(scheme.onSurfaceVariant, colors.ink2);
        expect(scheme.error, colors.crit);
        expect(scheme.outlineVariant, colors.line);
        expect(theme.dividerColor, colors.line);
      });

      test('uses Inter, with Noto Sans Arabic as its fallback (R6)', () {
        final text = theme.textTheme;
        for (final style in [
          text.bodySmall,
          text.bodyMedium,
          text.bodyLarge,
          text.labelLarge,
          text.titleMedium,
        ]) {
          expect(style?.fontFamily, SwitchloftFonts.ui);
          expect(style?.fontFamilyFallback?.first, SwitchloftFonts.arabic);
        }
      });

      test('headings use Bricolage Grotesque ExtraBold (R6)', () {
        final text = theme.textTheme;
        for (final style in [
          text.displayLarge,
          text.displayMedium,
          text.displaySmall,
          text.headlineLarge,
          text.headlineMedium,
          text.headlineSmall,
        ]) {
          expect(style?.fontFamily, SwitchloftFonts.heading);
          expect(style?.fontWeight, FontWeight.w800);
          expect(style?.fontFamilyFallback?.first, SwitchloftFonts.arabic);
        }
      });
    });
  }

  test('each font family is one that pubspec.yaml bundles (R6)', () {
    final pubspec = File('pubspec.yaml').readAsStringSync();
    for (final family in [
      SwitchloftFonts.ui,
      SwitchloftFonts.arabic,
      SwitchloftFonts.heading,
      SwitchloftFonts.mono,
    ]) {
      expect(pubspec, contains('- family: $family\n'), reason: family);
    }
  });

  testWidgets('context.colors gives the theme palette', (tester) async {
    late SwitchloftColors light;
    late SwitchloftColors dark;
    await tester.pumpWidget(
      MaterialApp(
        theme: switchloftTheme(Brightness.light),
        home: Builder(
          builder: (context) {
            light = context.colors;
            return Theme(
              data: switchloftTheme(Brightness.dark),
              child: Builder(
                builder: (context) {
                  dark = context.colors;
                  return const SizedBox();
                },
              ),
            );
          },
        ),
      ),
    );
    expect(light, SwitchloftColors.light);
    expect(dark, SwitchloftColors.dark);
  });

  testWidgets('without the extension, context.colors follows brightness', (
    tester,
  ) async {
    late SwitchloftColors colors;
    await tester.pumpWidget(
      MaterialApp(
        theme: ThemeData(brightness: Brightness.dark),
        home: Builder(
          builder: (context) {
            colors = context.colors;
            return const SizedBox();
          },
        ),
      ),
    );
    expect(colors, SwitchloftColors.dark);
  });
}
