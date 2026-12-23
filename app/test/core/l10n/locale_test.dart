// The app's language (spec M1-18, R3 and AC2): localeProvider drives
// MaterialApp.locale. With "system", an Arabic OS locale selects Arabic and
// any other locale English.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/features/inbox/ui/inbox_screen.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';

import '../../support/switchloft_app.dart';

const _en = Locale('en');
const _ar = Locale('ar');

/// The locale and direction the shell was built with.
(Locale, TextDirection) _shellLanguage(WidgetTester tester) {
  final context = tester.element(find.byType(AppShell));
  return (Localizations.localeOf(context), Directionality.of(context));
}

void main() {
  group('resolveAppLocale (R3)', () {
    const supported = [_en, _ar];
    for (final (system, expected) in [
      ([const Locale('ar')], _ar),
      ([const Locale('ar', 'EG')], _ar),
      ([const Locale('ar', 'SA'), const Locale('en', 'US')], _ar),
      ([const Locale.fromSubtags(languageCode: 'ar', scriptCode: 'Arab')], _ar),
      ([const Locale('en', 'US')], _en),
      ([const Locale('en', 'GB'), const Locale('ar')], _en),
      ([const Locale('fr', 'FR')], _en),
      ([const Locale('fr'), const Locale('ar')], _en),
      ([const Locale('und')], _en),
      (<Locale>[], _en),
    ]) {
      test('$system → $expected', () {
        expect(resolveAppLocale(system, supported), expected);
      });
    }

    test('no locale from the OS → English', () {
      expect(resolveAppLocale(null, supported), _en);
    });
  });

  test('each choice has its locale; system has none (R3)', () {
    expect(AppLanguage.system.locale, isNull);
    expect(AppLanguage.en.locale, _en);
    expect(AppLanguage.ar.locale, _ar);
  });

  test('starts with the stored language (M1-19, R4)', () {
    final container = ProviderContainer(
      overrides: [
        startupSettingsProvider.overrideWithValue(
          const StartupSettings(language: AppLanguage.ar),
        ),
      ],
    );
    addTearDown(container.dispose);
    expect(container.read(localeProvider), AppLanguage.ar);
  });

  test('choose switches at once, then stores the choice (M1-19, R3)', () async {
    final core = FakeCoreApi();
    final container = ProviderContainer(
      overrides: [coreApiProvider.overrideWithValue(core)],
    );
    addTearDown(container.dispose);
    final stored = container
        .read(localeProvider.notifier)
        .choose(AppLanguage.ar);
    expect(container.read(localeProvider), AppLanguage.ar);
    await stored;
    expect(core.settings, {'language': '"ar"'});
  });

  test('choose throws when the choice can\'t be stored, and keeps it '
      '(M1-19, R3)', () async {
    final core = FakeCoreApi()
      ..nextError = const BridgeError(code: ErrorCode.store, message: 'x');
    final container = ProviderContainer(
      overrides: [coreApiProvider.overrideWithValue(core)],
    );
    addTearDown(container.dispose);
    await expectLater(
      container.read(localeProvider.notifier).choose(AppLanguage.en),
      throwsA(isA<BridgeError>()),
    );
    expect(container.read(localeProvider), AppLanguage.en);
    expect(core.settings, isEmpty);
  });

  testWidgets('the app starts with the system language (R3)', (tester) async {
    final container = await pumpSwitchloft(tester);
    expect(container.read(localeProvider), AppLanguage.system);
    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.locale, isNull);
    expect(app.supportedLocales, AppLocalizations.supportedLocales);
  });

  testWidgets('switching to ar makes the app right-to-left, with the rail '
      'on the right (AC2)', (tester) async {
    final container = await pumpSwitchloft(tester);
    expect(_shellLanguage(tester), (_en, TextDirection.ltr));

    container.read(localeProvider.notifier).set(AppLanguage.ar);
    await tester.pumpAndSettle();

    expect(tester.widget<MaterialApp>(find.byType(MaterialApp)).locale, _ar);
    expect(_shellLanguage(tester), (_ar, TextDirection.rtl));
    final window = tester.getRect(find.byType(AppShell));
    final rail = tester.getRect(find.byKey(const ValueKey('rail')));
    final content = tester.getRect(find.byType(InboxScreen));
    expect(rail.right, window.right);
    expect(rail.left, greaterThanOrEqualTo(content.right));

    container.read(localeProvider.notifier).set(AppLanguage.en);
    await tester.pumpAndSettle();
    expect(_shellLanguage(tester), (_en, TextDirection.ltr));
    expect(tester.getRect(find.byKey(const ValueKey('rail'))).left, 0);
  });

  testWidgets('with system, an Arabic OS locale selects Arabic (R3)', (
    tester,
  ) async {
    tester.platformDispatcher.localesTestValue = const [Locale('ar', 'EG')];
    addTearDown(tester.platformDispatcher.clearLocalesTestValue);
    await pumpSwitchloft(tester);
    expect(_shellLanguage(tester), (_ar, TextDirection.rtl));
  });

  testWidgets('with system, any other OS locale selects English (R3)', (
    tester,
  ) async {
    tester.platformDispatcher.localesTestValue = const [
      Locale('fr', 'FR'),
      Locale('ar'),
    ];
    addTearDown(tester.platformDispatcher.clearLocalesTestValue);
    await pumpSwitchloft(tester);
    expect(_shellLanguage(tester), (_en, TextDirection.ltr));
  });

  testWidgets('a chosen language wins over the OS locale (R3)', (tester) async {
    tester.platformDispatcher.localesTestValue = const [Locale('ar', 'EG')];
    addTearDown(tester.platformDispatcher.clearLocalesTestValue);
    final container = await pumpSwitchloft(tester);
    container.read(localeProvider.notifier).set(AppLanguage.en);
    await tester.pumpAndSettle();
    expect(_shellLanguage(tester), (_en, TextDirection.ltr));
  });

  testWidgets("in Arabic, Material's own strings are Arabic too", (
    tester,
  ) async {
    // Material moved into material_ui (Flutter 3.50): its localizations must
    // come from there, or Material widgets find none for Arabic.
    final container = await pumpSwitchloft(tester);
    container.read(localeProvider.notifier).set(AppLanguage.ar);
    await tester.pumpAndSettle();
    final context = tester.element(find.byType(AppShell));
    final material = MaterialLocalizations.of(context);
    expect(material, isA<GlobalMaterialLocalizations>());
    expect(material.backButtonTooltip, matches(RegExp('[\u0600-\u06FF]')));
    expect(WidgetsLocalizations.of(context).textDirection, TextDirection.rtl);
    expect(tester.takeException(), isNull);
  });
}
