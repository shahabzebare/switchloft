// The Settings screen (spec M1-19): its sections and routes (R1),
// Appearance and Language, which apply at once and are stored (R2, R3,
// AC1), the placeholders (R5) and About (R6, AC3). Storage has its own
// tests (spec M3-13).
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/links.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/core/widgets/empty_state.dart';
import 'package:switchloft/features/settings/data/licenses.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';
import 'package:switchloft/features/settings/ui/settings_screen.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

import '../../support/switchloft_app.dart';

final _en = lookupAppLocalizations(const Locale('en'));

const _info = AppInfo(
  appVersion: '0.3.1',
  coreVersion: '0.2.9',
  schemaVersion: 6,
);

Finder _sectionItem(SettingsSection section) =>
    find.byKey(ValueKey<SettingsSection>(section));

Finder get _list => find.byKey(const ValueKey('settings-list'));

Finder get _content => find.byKey(const ValueKey('settings-content'));

/// The disclaimer as brand/README.md has it (runs from app/).
String _brandDisclaimer() {
  final lines = File('../brand/README.md').readAsLinesSync();
  final heading = lines.indexWhere((line) => line.startsWith('## Disclaimer'));
  return lines
      .skip(heading + 1)
      .firstWhere((line) => line.startsWith('> '))
      .substring(2)
      .trim();
}

/// Opens [path] in the app on [core], and returns the providers.
Future<({FakeCoreApi core, ProviderContainer container})> _open(
  WidgetTester tester,
  String path, {
  FakeCoreApi? core,
  AppInfo? appInfo = _info,
  LinkOpener? openLink,
}) async {
  final fake = core ?? FakeCoreApi();
  final container = await pumpSwitchloft(
    tester,
    core: fake,
    appInfo: appInfo,
    openLink: openLink,
  );
  container.read(routerProvider).go(path);
  await tester.pumpAndSettle();
  return (core: fake, container: container);
}

void main() {
  group('sections and routes (R1)', () {
    testWidgets('/settings opens Appearance, with the seven sections in the '
        'list, in order', (tester) async {
      await _open(tester, AppDestination.settings.path);

      final screen = tester.widget<SettingsScreen>(find.byType(SettingsScreen));
      expect(screen.section, SettingsSection.appearance);
      expect(SettingsSection.values.map((section) => section.name), [
        'appearance',
        'language',
        'notifications',
        'privacy',
        'storage',
        'shortcuts',
        'about',
      ]);
      double? lastTop;
      for (final section in SettingsSection.values) {
        expect(
          find.descendant(
            of: _sectionItem(section),
            matching: find.text(section.label(_en)),
          ),
          findsOneWidget,
          reason: section.name,
        );
        final top = tester.getRect(_sectionItem(section)).top;
        if (lastTop != null) expect(top, greaterThan(lastTop));
        lastTop = top;
      }
      expect(
        find.descendant(
          of: _content,
          matching: find.text(SettingsSection.appearance.label(_en)),
        ),
        findsOneWidget,
      );
    });

    for (final section in SettingsSection.values) {
      testWidgets('/settings/${section.name} shows ${section.name}, selected '
          'in the list', (tester) async {
        final opened = await _open(tester, '/settings/${section.name}');
        final router = opened.container.read(routerProvider);
        expect(router.state.uri.path, section.path);
        expect(
          tester.widget<SettingsScreen>(find.byType(SettingsScreen)).section,
          section,
        );
        for (final other in SettingsSection.values) {
          expect(
            tester.getSemantics(_sectionItem(other)),
            isSemantics(isSelected: other == section, isButton: true),
            reason: other.name,
          );
        }
        // Its heading or placeholder names it.
        expect(
          find.descendant(
            of: _content,
            matching: find.text(section.label(_en)),
          ),
          findsOneWidget,
        );
      });
    }

    testWidgets('choosing a section in the list opens its route', (
      tester,
    ) async {
      final opened = await _open(tester, AppDestination.settings.path);
      final router = opened.container.read(routerProvider);
      for (final section in [
        SettingsSection.about,
        SettingsSection.privacy,
        SettingsSection.appearance,
      ]) {
        await tester.tap(_sectionItem(section));
        await tester.pumpAndSettle();
        expect(router.state.uri.path, section.path);
        expect(
          tester.widget<SettingsScreen>(find.byType(SettingsScreen)).section,
          section,
        );
      }
      // The list stays: the content changes in place.
      expect(find.byType(SettingsScreen), findsOneWidget);
    });

    testWidgets('an unknown section opens Appearance', (tester) async {
      await _open(tester, '/settings/telemetry');
      expect(
        tester.widget<SettingsScreen>(find.byType(SettingsScreen)).section,
        SettingsSection.appearance,
      );
    });

    testWidgets('Tab reaches a section, which shows a focus ring and opens '
        'with Enter', (tester) async {
      final opened = await _open(tester, AppDestination.settings.path);
      final router = opened.container.read(routerProvider);
      const about = SettingsSection.about;
      // The focus node of the item's button: the one above its label.
      FocusNode item() => Focus.of(
        tester.element(
          find.descendant(
            of: _sectionItem(about),
            matching: find.text(about.label(_en)),
          ),
        ),
      );
      for (var i = 0; i < 30 && !item().hasPrimaryFocus; i++) {
        await tester.sendKeyEvent(LogicalKeyboardKey.tab);
        await tester.pump();
      }
      expect(item().hasPrimaryFocus, isTrue);

      final button = tester.widget<ButtonStyleButton>(
        find.descendant(
          of: _sectionItem(about),
          matching: find.byWidgetPredicate((w) => w is ButtonStyleButton),
        ),
      );
      final side = button.style?.side?.resolve({WidgetState.focused});
      expect(side?.width, greaterThan(0));
      expect(button.style?.side?.resolve({}), BorderSide.none);

      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(router.state.uri.path, about.path);
    });

    testWidgets('on a desktop width, the list and the content are side by '
        'side, the list at the start', (tester) async {
      await _open(tester, AppDestination.settings.path);
      var list = tester.getRect(_list);
      var content = tester.getRect(_content);
      expect(list.right, lessThanOrEqualTo(content.left));
      expect(list.top, content.top);

      final opened = await _open(tester, AppDestination.settings.path);
      opened.container.read(localeProvider.notifier).set(AppLanguage.ar);
      await tester.pumpAndSettle();
      list = tester.getRect(_list);
      content = tester.getRect(_content);
      expect(list.left, greaterThanOrEqualTo(content.right), reason: 'RTL');
    });

    testWidgets('on a narrow window, the list sits above the content', (
      tester,
    ) async {
      await _open(tester, AppDestination.settings.path);
      tester.view.physicalSize = const Size(
        AppRail.width + SettingsScreen.twoPaneMinWidth - 1,
        900,
      );
      await tester.pumpAndSettle();
      final list = tester.getRect(_list);
      final content = tester.getRect(_content);
      expect(list.bottom, lessThanOrEqualTo(content.top));
      expect(content.width, greaterThan(list.width / 2));
      expect(tester.takeException(), isNull);
    });
  });

  group('Appearance (R2, AC1)', () {
    testWidgets('it offers System, Light and Dark, with the current one '
        'checked', (tester) async {
      await _open(tester, SettingsSection.appearance.path);
      for (final (mode, label) in [
        (ThemeMode.system, _en.settingsThemeSystem),
        (ThemeMode.light, _en.settingsThemeLight),
        (ThemeMode.dark, _en.settingsThemeDark),
      ]) {
        final option = find.byKey(ValueKey<ThemeMode>(mode));
        expect(
          find.descendant(of: option, matching: find.text(label)),
          findsOneWidget,
        );
        expect(
          tester.getSemantics(option),
          isSemantics(isChecked: mode == ThemeMode.system),
          reason: mode.name,
        );
      }
    });

    testWidgets('choosing Dark calls set_setting("appearance.theme", '
        '"\\"dark\\"") and switches the theme (AC1)', (tester) async {
      final opened = await _open(tester, SettingsSection.appearance.path);
      expect(
        Theme.of(tester.element(find.byType(AppShell))).brightness,
        Brightness.light,
      );

      await tester.tap(find.byKey(const ValueKey<ThemeMode>(ThemeMode.dark)));
      await tester.pumpAndSettle();

      expect(opened.core.settings, {'appearance.theme': '"dark"'});
      expect(opened.container.read(themeModeProvider), ThemeMode.dark);
      final context = tester.element(find.byType(AppShell));
      expect(Theme.of(context).brightness, Brightness.dark);
      expect(
        Theme.of(context).extension<SwitchloftColors>(),
        SwitchloftColors.dark,
      );
      expect(
        tester.getSemantics(
          find.byKey(const ValueKey<ThemeMode>(ThemeMode.dark)),
        ),
        isSemantics(isChecked: true),
      );
    });

    testWidgets('Light and System store "light" and "system"', (tester) async {
      final opened = await _open(tester, SettingsSection.appearance.path);
      for (final mode in [ThemeMode.light, ThemeMode.system]) {
        await tester.tap(find.byKey(ValueKey<ThemeMode>(mode)));
        await tester.pumpAndSettle();
        expect(opened.core.settings, {'appearance.theme': '"${mode.name}"'});
        expect(opened.container.read(themeModeProvider), mode);
      }
    });

    testWidgets('a choice that can\'t be stored still applies, and says so', (
      tester,
    ) async {
      final opened = await _open(tester, SettingsSection.appearance.path);
      opened.core.nextError = const BridgeError(
        code: ErrorCode.store,
        message: 'disk full',
      );
      await tester.tap(find.byKey(const ValueKey<ThemeMode>(ThemeMode.dark)));
      await tester.pumpAndSettle();
      expect(opened.core.settings, isEmpty);
      expect(opened.container.read(themeModeProvider), ThemeMode.dark);
      expect(find.text(_en.settingsSaveFailed), findsOneWidget);
    });
  });

  group('Language (R3, AC1)', () {
    testWidgets('it offers System, English and العربية, each in its own '
        'language, with the current one checked', (tester) async {
      final opened = await _open(tester, SettingsSection.language.path);
      void expectOptions() {
        for (final (language, label) in [
          (AppLanguage.system, null),
          (AppLanguage.en, 'English'),
          (AppLanguage.ar, 'العربية'),
        ]) {
          final option = find.byKey(ValueKey<AppLanguage>(language));
          expect(option, findsOneWidget);
          if (label != null) {
            expect(
              find.descendant(of: option, matching: find.text(label)),
              findsOneWidget,
            );
          }
          expect(
            tester.getSemantics(option),
            isSemantics(
              isChecked: language == opened.container.read(localeProvider),
            ),
          );
        }
      }

      expect(
        find.descendant(
          of: find.byKey(const ValueKey<AppLanguage>(AppLanguage.system)),
          matching: find.text(_en.settingsLanguageSystem),
        ),
        findsOneWidget,
      );
      expectOptions();
      opened.container.read(localeProvider.notifier).set(AppLanguage.ar);
      await tester.pumpAndSettle();
      expectOptions();
    });

    testWidgets('choosing العربية stores "ar" and switches the app to RTL '
        '(AC1)', (tester) async {
      final opened = await _open(tester, SettingsSection.language.path);
      expect(
        Directionality.of(tester.element(find.byType(AppShell))),
        TextDirection.ltr,
      );

      await tester.tap(find.byKey(const ValueKey<AppLanguage>(AppLanguage.ar)));
      await tester.pumpAndSettle();

      expect(opened.core.settings, {'language': '"ar"'});
      expect(opened.container.read(localeProvider), AppLanguage.ar);
      final context = tester.element(find.byType(AppShell));
      expect(Directionality.of(context), TextDirection.rtl);
      expect(Localizations.localeOf(context), const Locale('ar'));
      final rail = tester.getRect(find.byKey(const ValueKey('rail')));
      expect(rail.right, tester.getRect(find.byType(AppShell)).right);
    });

    testWidgets('English and System store "en" and "system"', (tester) async {
      final opened = await _open(tester, SettingsSection.language.path);
      for (final language in [AppLanguage.en, AppLanguage.system]) {
        await tester.tap(find.byKey(ValueKey<AppLanguage>(language)));
        await tester.pumpAndSettle();
        expect(opened.core.settings, {'language': '"${language.name}"'});
        expect(opened.container.read(localeProvider), language);
      }
    });
  });

  group('the placeholders (R5, AC3)', () {
    // Privacy has its switches since M3-19 (#82).
    final placeholders = [
      SettingsSection.notifications,
      SettingsSection.shortcuts,
    ];

    test('exactly two sections are placeholders: Privacy (spec M3-19) and '
        'Storage (spec M3-13) are real now', () {
      expect(
        SettingsSection.values.where((section) => section.isPlaceholder),
        placeholders,
      );
    });

    for (final section in placeholders) {
      testWidgets('${section.name} says it comes in a later version', (
        tester,
      ) async {
        await _open(tester, section.path);
        final state = tester.widget<EmptyState>(
          find.descendant(of: _content, matching: find.byType(EmptyState)),
        );
        expect(state.title, section.label(_en));
        expect(state.message, _en.settingsComingLater);
        expect(state.icon, section.icon);
        expect(find.text(_en.settingsComingLater), findsOneWidget);
      });
    }

    testWidgets('Appearance, Language, Privacy, Storage and About are not '
        'placeholders', (tester) async {
      for (final section in [
        SettingsSection.appearance,
        SettingsSection.language,
        SettingsSection.privacy,
        SettingsSection.storage,
        SettingsSection.about,
      ]) {
        await _open(tester, section.path);
        expect(find.text(_en.settingsComingLater), findsNothing);
      }
    });
  });

  group('About (R6, AC3)', () {
    testWidgets('it shows both versions from AppInfo', (tester) async {
      await _open(tester, SettingsSection.about.path);
      expect(find.text(_en.settingsAboutAppVersion('0.3.1')), findsOneWidget);
      expect(find.text(_en.settingsAboutCoreVersion('0.2.9')), findsOneWidget);
    });

    testWidgets('without AppInfo, the versions are unknown', (tester) async {
      await _open(tester, SettingsSection.about.path, appInfo: null);
      final unknown = _en.settingsAboutVersionUnknown;
      expect(find.text(_en.settingsAboutAppVersion(unknown)), findsOneWidget);
      expect(find.text(_en.settingsAboutCoreVersion(unknown)), findsOneWidget);
    });

    testWidgets('it shows the disclaimer, word for word from '
        'brand/README.md', (tester) async {
      final disclaimer = _brandDisclaimer();
      expect(
        disclaimer,
        'Switchloft is an independent open-source project. It is not '
        'affiliated with, endorsed by or sponsored by WhatsApp, Meta or '
        'devlike.pro. WhatsApp is a trademark of Meta Platforms, Inc.',
      );
      expect(_en.settingsAboutDisclaimer, disclaimer);
      await _open(tester, SettingsSection.about.path);
      expect(find.text(disclaimer), findsOneWidget);
    });

    testWidgets('in Arabic, it shows the Arabic disclaimer', (tester) async {
      final opened = await _open(tester, SettingsSection.about.path);
      opened.container.read(localeProvider.notifier).set(AppLanguage.ar);
      await tester.pumpAndSettle();
      final ar = lookupAppLocalizations(const Locale('ar'));
      expect(ar.settingsAboutDisclaimer, isNot(_en.settingsAboutDisclaimer));
      expect(find.text(ar.settingsAboutDisclaimer), findsOneWidget);
      expect(find.text(_en.settingsAboutDisclaimer), findsNothing);
    });

    testWidgets('the project link opens github.com/shahabzebare/switchloft', (
      tester,
    ) async {
      final opened = <Uri>[];
      await _open(
        tester,
        SettingsSection.about.path,
        openLink: (uri) async {
          opened.add(uri);
          return true;
        },
      );
      final link = find.text('github.com/shahabzebare/switchloft');
      expect(link, findsOneWidget);
      expect(tester.getSemantics(link), isSemantics(isLink: true));
      await tester.tap(link);
      await tester.pumpAndSettle();
      expect(opened, [Uri.parse('https://github.com/shahabzebare/switchloft')]);
    });

    testWidgets('Licenses opens the license page, which lists NOTICE as '
        'Switchloft (AC3)', (tester) async {
      registerAppLicenses();
      await _open(tester, SettingsSection.about.path);

      await tester.tap(find.text(_en.settingsAboutLicenses));
      await tester.pumpAndSettle();
      expect(find.byType(LicensePage), findsOneWidget);

      final notice = find.ancestor(
        of: find.text('Switchloft'),
        matching: find.byType(ListTile),
      );
      expect(notice, findsOneWidget);
      for (final font in fontLicenseAssets.keys) {
        expect(
          find.ancestor(of: find.text(font), matching: find.byType(ListTile)),
          findsOneWidget,
          reason: font,
        );
      }
      await tester.tap(notice);
      await tester.pumpAndSettle();
      expect(
        find.textContaining('Copyright 2026 The Switchloft Authors'),
        findsOneWidget,
      );
      // A row of NOTICE's third-party table is a line of its own, not part
      // of one paragraph with the whole table.
      final interRow = File(noticeAsset)
          .readAsLinesSync()
          .firstWhere((line) => line.startsWith('| Inter ('));
      expect(find.text(interRow), findsOneWidget);
    });
  });
}
