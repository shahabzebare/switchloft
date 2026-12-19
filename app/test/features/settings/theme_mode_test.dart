// themeModeProvider drives the app's theme (spec M1-17, R7, AC3). It starts
// with the stored theme, and a choice is stored (spec M1-19, R2, R4).
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';

import '../../support/switchloft_app.dart';

void main() {
  SwitchloftColors? paletteOf(WidgetTester tester) =>
      Theme.of(tester.element(find.byType(AppShell))).extension();

  Color railColor(WidgetTester tester) {
    final rail = tester.widget<Container>(find.byKey(const ValueKey('rail')));
    return (rail.decoration! as BoxDecoration).color!;
  }

  test('starts at system (R7)', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    expect(container.read(themeModeProvider), ThemeMode.system);
  });

  test('starts with the stored theme (M1-19, R4)', () {
    final container = ProviderContainer(
      overrides: [
        startupSettingsProvider.overrideWithValue(
          const StartupSettings(theme: ThemeMode.dark),
        ),
      ],
    );
    addTearDown(container.dispose);
    expect(container.read(themeModeProvider), ThemeMode.dark);
  });

  test('choose switches at once, then stores the choice (M1-19, R2)', () async {
    final core = FakeCoreApi();
    final container = ProviderContainer(
      overrides: [coreApiProvider.overrideWithValue(core)],
    );
    addTearDown(container.dispose);
    final stored = container
        .read(themeModeProvider.notifier)
        .choose(ThemeMode.dark);
    expect(container.read(themeModeProvider), ThemeMode.dark);
    await stored;
    expect(core.settings, {'appearance.theme': '"dark"'});
  });

  test('choose throws when the choice can\'t be stored, and keeps it '
      '(M1-19, R2)', () async {
    final core = FakeCoreApi()
      ..nextError = const BridgeError(code: ErrorCode.store, message: 'x');
    final container = ProviderContainer(
      overrides: [coreApiProvider.overrideWithValue(core)],
    );
    addTearDown(container.dispose);
    await expectLater(
      container.read(themeModeProvider.notifier).choose(ThemeMode.light),
      throwsA(isA<BridgeError>()),
    );
    expect(container.read(themeModeProvider), ThemeMode.light);
    expect(core.settings, isEmpty);
  });

  test('set changes it, without storing it', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    for (final mode in [ThemeMode.dark, ThemeMode.light, ThemeMode.system]) {
      container.read(themeModeProvider.notifier).set(mode);
      expect(container.read(themeModeProvider), mode);
    }
  });

  testWidgets('changing it rebuilds the app with the dark palette (R7, AC3)', (
    tester,
  ) async {
    final container = await pumpSwitchloft(tester);
    expect(paletteOf(tester), SwitchloftColors.light);
    expect(railColor(tester), SwitchloftColors.light.surface2);

    container.read(themeModeProvider.notifier).set(ThemeMode.dark);
    await tester.pumpAndSettle();

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.themeMode, ThemeMode.dark);
    expect(paletteOf(tester), SwitchloftColors.dark);
    expect(railColor(tester), SwitchloftColors.dark.surface2);

    container.read(themeModeProvider.notifier).set(ThemeMode.light);
    await tester.pumpAndSettle();
    expect(paletteOf(tester), SwitchloftColors.light);
  });

  testWidgets('in system mode, the app follows the system (R7)', (
    tester,
  ) async {
    tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
    addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
    await pumpSwitchloft(tester);

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.themeMode, ThemeMode.system);
    expect(paletteOf(tester), SwitchloftColors.dark);
  });
}
