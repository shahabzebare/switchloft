// The golden harness itself (spec M1-18, R7): four variants, each in its
// theme, direction and language. Runs on every OS: it compares no pixels.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/tokens.dart';

import 'golden_harness.dart';

void main() {
  test('the variants: light and dark, LTR in English and RTL in Arabic', () {
    expect(
      [
        for (final v in GoldenVariant.values)
          (v.id, v.brightness, v.locale.languageCode),
      ],
      [
        ('light_ltr', Brightness.light, 'en'),
        ('light_rtl', Brightness.light, 'ar'),
        ('dark_ltr', Brightness.dark, 'en'),
        ('dark_rtl', Brightness.dark, 'ar'),
      ],
    );
  });

  test('a golden is goldens/<name>_<variant>.png, next to its test', () {
    expect(
      goldenFile('app_shell_ready', GoldenVariant.darkRtl),
      'goldens/app_shell_ready_dark_rtl.png',
    );
  });

  for (final variant in GoldenVariant.values) {
    testWidgets('GoldenFrame shows ${variant.id} in its theme, direction and '
        'language', (tester) async {
      late BuildContext inside;
      await tester.pumpWidget(
        GoldenFrame(
          variant: variant,
          child: Builder(
            builder: (context) {
              inside = context;
              return Text(AppLocalizations.of(context).tagline);
            },
          ),
        ),
      );
      final rtl = variant.locale.languageCode == 'ar';
      expect(Theme.of(inside).brightness, variant.brightness);
      expect(
        Theme.of(inside).extension<SwitchloftColors>(),
        SwitchloftColors.of(variant.brightness),
      );
      expect(Localizations.localeOf(inside), variant.locale);
      expect(
        Directionality.of(inside),
        rtl ? TextDirection.rtl : TextDirection.ltr,
      );
      expect(
        find.text(lookupAppLocalizations(variant.locale).tagline),
        findsOneWidget,
      );
      // Inside a Material, so text gets the theme's style.
      expect(
        find.ancestor(of: find.byType(Text), matching: find.byType(Material)),
        findsWidgets,
      );
      expect(
        find.ancestor(of: find.byType(Text), matching: find.byKey(goldenKey)),
        findsOneWidget,
      );
    });
  }
}
