// The app starts with the stored theme and language (spec M1-19, R4, AC2):
// it reads them after init and before the first frame, and a missing,
// unknown or corrupt value falls back to system.
import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/shell/app_shell.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/settings/data/licenses.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/state/privacy.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';
import 'package:switchloft/main.dart';

const _config = InitConfig(
  appDataDir: '/data',
  cacheDir: '/cache',
  logsDir: '/logs',
  locale: 'en',
  platform: 'test',
);

/// A core that counts its calls, to show what startSwitchloft asked.
class _CountingCore extends FakeCoreApi {
  _CountingCore({super.settings});

  final List<String> calls = [];

  @override
  Future<AppInfo> init(InitConfig config) {
    calls.add('init');
    return super.init(config);
  }

  @override
  Future<List<SettingDto>> getSettings() {
    calls.add('getSettings');
    return super.getSettings();
  }
}

/// Starts the app as `runSwitchloft` does, on [core], and draws one frame.
Future<ProviderContainer> _startAndDrawOneFrame(
  WidgetTester tester,
  CoreApi core,
) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final app = await startSwitchloft(core, _config);
  // pumpWidget draws exactly one frame: the first one.
  await tester.pumpWidget(app);
  return tester.container();
}

/// The theme and direction that the shell was drawn with.
(Brightness, TextDirection, Locale) _look(WidgetTester tester) {
  final context = tester.element(find.byType(AppShell));
  return (
    Theme.of(context).brightness,
    Directionality.of(context),
    Localizations.localeOf(context),
  );
}

void main() {
  group('the stored values (R2, R3, R4)', () {
    test('each theme mode has its stored value', () {
      expect(storedThemeMode(ThemeMode.system), 'system');
      expect(storedThemeMode(ThemeMode.light), 'light');
      expect(storedThemeMode(ThemeMode.dark), 'dark');
      for (final mode in ThemeMode.values) {
        expect(themeModeFromStored(storedThemeMode(mode)), mode);
      }
    });

    test('each language has its stored value', () {
      expect(AppLanguage.system.stored, 'system');
      expect(AppLanguage.en.stored, 'en');
      expect(AppLanguage.ar.stored, 'ar');
      for (final language in AppLanguage.values) {
        expect(AppLanguage.fromStored(language.stored), language);
      }
    });

    for (final value in <Object?>[
      null,
      '',
      'Dark',
      'blue',
      1,
      true,
      ['dark'],
    ]) {
      test('the theme value $value means system', () {
        expect(themeModeFromStored(value), ThemeMode.system);
      });
      test('the language value $value means system', () {
        expect(AppLanguage.fromStored(value), AppLanguage.system);
      });
    }

    test('fromStored reads the privacy switches too, defaults when missing '
        '(M3-19, R7)', () {
      expect(
        StartupSettings.fromStored({
          'privacy.keep_phone_notifications': 'false',
          'privacy.online_on_focus': 'true',
        }),
        const StartupSettings(
          privacy: PrivacySettings(
            keepPhoneNotifications: false,
            onlineOnFocus: true,
          ),
        ),
      );
      expect(StartupSettings.fromStored({}).privacy, const PrivacySettings());
    });

    test('fromStored reads both from JSON text', () {
      expect(
        StartupSettings.fromStored({
          'appearance.theme': '"dark"',
          'language': '"ar"',
          'other': '42',
        }),
        const StartupSettings(theme: ThemeMode.dark, language: AppLanguage.ar),
      );
      expect(
        StartupSettings.fromStored({'appearance.theme': '"light"'}),
        const StartupSettings(theme: ThemeMode.light),
      );
      expect(StartupSettings.fromStored({}), const StartupSettings());
    });

    test('fromStored: a corrupt or unknown value is system', () {
      expect(
        StartupSettings.fromStored({
          'appearance.theme': '"dark',
          'language': 'ar',
        }),
        const StartupSettings(),
      );
      expect(
        StartupSettings.fromStored({
          'appearance.theme': '"sepia"',
          'language': '"fr"',
        }),
        const StartupSettings(),
      );
      expect(
        StartupSettings.fromStored({
          'appearance.theme': '{"mode": "dark"}',
          'language': 'null',
        }),
        const StartupSettings(),
      );
    });

    test('readStartupSettings reads them from the core', () async {
      final core = FakeCoreApi(
        settings: {'appearance.theme': '"light"', 'language': '"en"'},
      );
      expect(
        await readStartupSettings(core),
        const StartupSettings(theme: ThemeMode.light, language: AppLanguage.en),
      );
    });

    test(
      'readStartupSettings: when the core can\'t read them, system',
      () async {
        final core = FakeCoreApi(
          settings: {'appearance.theme': '"dark"', 'language': '"ar"'},
        )..nextError = const BridgeError(code: ErrorCode.store, message: 'x');
        expect(await readStartupSettings(core), const StartupSettings());
      },
    );

    test('readStartupSettings: any other failure is system too (R4)', () async {
      // For example a panic of the generated bindings: the app must still
      // draw its first frame.
      expect(
        await readStartupSettings(_SettingsFailCore(StateError('panic'))),
        const StartupSettings(),
      );
    });
  });

  group('startSwitchloft (R4, AC2)', () {
    testWidgets('stored dark and ar: the first frame is dark and RTL', (
      tester,
    ) async {
      final core = _CountingCore(
        settings: {'appearance.theme': '"dark"', 'language': '"ar"'},
      );
      final container = await _startAndDrawOneFrame(tester, core);

      expect(core.calls, ['init', 'getSettings']);
      expect(_look(tester), (
        Brightness.dark,
        TextDirection.rtl,
        const Locale('ar'),
      ));
      final context = tester.element(find.byType(AppShell));
      expect(
        Theme.of(context).extension<SwitchloftColors>(),
        SwitchloftColors.dark,
      );
      final rail = tester.getRect(find.byKey(const ValueKey('rail')));
      expect(rail.right, kDefaultWindowSize.width, reason: 'rail at the right');
      expect(container.read(themeModeProvider), ThemeMode.dark);
      expect(container.read(localeProvider), AppLanguage.ar);
    });

    testWidgets('stored light and en win over a dark Arabic system', (
      tester,
    ) async {
      tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      tester.platformDispatcher.localesTestValue = const [Locale('ar')];
      addTearDown(tester.platformDispatcher.clearLocalesTestValue);
      await _startAndDrawOneFrame(
        tester,
        FakeCoreApi(
          settings: {'appearance.theme': '"light"', 'language': '"en"'},
        ),
      );
      expect(_look(tester), (
        Brightness.light,
        TextDirection.ltr,
        const Locale('en'),
      ));
    });

    testWidgets('a corrupt stored value falls back to system', (tester) async {
      tester.platformDispatcher.platformBrightnessTestValue = Brightness.dark;
      addTearDown(tester.platformDispatcher.clearPlatformBrightnessTestValue);
      tester.platformDispatcher.localesTestValue = const [Locale('ar', 'EG')];
      addTearDown(tester.platformDispatcher.clearLocalesTestValue);
      final container = await _startAndDrawOneFrame(
        tester,
        FakeCoreApi(
          settings: {'appearance.theme': '{not json', 'language': '"klingon"'},
        ),
      );
      expect(container.read(themeModeProvider), ThemeMode.system);
      expect(container.read(localeProvider), AppLanguage.system);
      // System: the dark Arabic OS.
      expect(_look(tester), (
        Brightness.dark,
        TextDirection.rtl,
        const Locale('ar'),
      ));
    });

    testWidgets('nothing stored: system', (tester) async {
      final container = await _startAndDrawOneFrame(tester, FakeCoreApi());
      expect(container.read(themeModeProvider), ThemeMode.system);
      expect(container.read(localeProvider), AppLanguage.system);
      expect(_look(tester), (
        Brightness.light,
        TextDirection.ltr,
        const Locale('en'),
      ));
    });

    testWidgets('a core that failed to start: system, and the error shows', (
      tester,
    ) async {
      const error = BridgeError(code: ErrorCode.store, message: 'locked');
      final core = _CountingCore(
        settings: {'appearance.theme': '"dark"', 'language': '"ar"'},
      )..nextError = error;
      final container = await _startAndDrawOneFrame(tester, core);
      expect(core.calls, ['init'], reason: 'nothing to read from');
      expect(container.read(coreStartErrorProvider), error);
      expect(container.read(appInfoProvider), isNull);
      expect(container.read(themeModeProvider), ThemeMode.system);
      expect(container.read(localeProvider), AppLanguage.system);
    });

    testWidgets('the versions from init reach appInfoProvider (R6)', (
      tester,
    ) async {
      const info = AppInfo(
        appVersion: '1.2.3',
        coreVersion: '4.5.6',
        schemaVersion: 7,
      );
      final container = await _startAndDrawOneFrame(
        tester,
        FakeCoreApi(appInfo: info),
      );
      expect(container.read(appInfoProvider), info);
      expect(container.read(coreStartErrorProvider), isNull);
    });

    testWidgets('it starts the app itself', (tester) async {
      await _startAndDrawOneFrame(tester, FakeCoreApi());
      expect(find.byType(SwitchloftApp), findsOneWidget);
    });

    testWidgets('it registers NOTICE and the fonts for the license page '
        '(R6)', (tester) async {
      await _startAndDrawOneFrame(tester, FakeCoreApi());
      final entries = await tester.runAsync(
        () => LicenseRegistry.licenses.toList(),
      );
      final packages = {for (final entry in entries!) ...entry.packages};
      expect(packages, containsAll(['Switchloft', ...fontLicenseAssets.keys]));
    });
  });
}

/// A core whose `getSettings` fails with something other than a
/// [BridgeError].
class _SettingsFailCore extends FakeCoreApi {
  _SettingsFailCore(this.error);

  final Object error;

  @override
  Future<List<SettingDto>> getSettings() => Future.error(error);
}
