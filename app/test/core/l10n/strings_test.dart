// Every user-visible string comes from AppLocalizations (spec M1-18, R2):
// in Arabic, no screen of the shell shows English, and "Switchloft" stays
// as it is.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/shell/destinations.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

import '../../support/switchloft_app.dart';

/// Names that stay in Latin letters in every language: the app, WAHA, the
/// names in the disclaimer and the project link (spec M1-19, R6), and the
/// fake server's own data on its card and its rail dot (spec M1-20): its
/// name, its host and its engine.
const _kept = [
  'Switchloft',
  'WAHA',
  'WhatsApp',
  'Meta Platforms, Inc.',
  'Meta',
  'devlike.pro',
  'github.com/shahabzebare/switchloft',
  'Office',
  'waha.example.com',
  'GOWS',
];

/// Every text on screen: texts, rich texts and tooltips.
List<String> _textsOnScreen(WidgetTester tester) => [
  for (final text in tester.widgetList<RichText>(find.byType(RichText)))
    text.text.toPlainText(),
  for (final tooltip in tester.widgetList<Tooltip>(find.byType(Tooltip)))
    ?tooltip.message,
];

/// The Latin words left in [text] once the kept names are taken out.
Iterable<String> _english(String text) {
  var rest = text;
  for (final name in _kept) {
    rest = rest.replaceAll(name, '');
  }
  return RegExp('[A-Za-z]+').allMatches(rest).map((m) => m.group(0)!);
}

String _status(WidgetTester tester) =>
    tester.widget<Text>(find.byKey(const ValueKey('core-status'))).data ?? '';

void main() {
  final ar = lookupAppLocalizations(const Locale('ar'));

  for (final destination in AppDestination.values) {
    testWidgets('in Arabic, ${destination.name} shows no English (R2)', (
      tester,
    ) async {
      final container = await pumpSwitchloft(
        tester,
        core: FakeCoreApi(servers: [fakeServer()]),
      );
      container.read(localeProvider.notifier).set(AppLanguage.ar);
      container.read(routerProvider).go(destination.path);
      await tester.pumpAndSettle();

      final texts = _textsOnScreen(tester);
      expect(texts, isNotEmpty);
      for (final text in texts) {
        expect(_english(text), isEmpty, reason: '"$text" is English');
      }
    });
  }

  for (final section in SettingsSection.values) {
    testWidgets('in Arabic, the ${section.name} settings show no English '
        '(M1-19, R7)', (tester) async {
      final container = await pumpSwitchloft(
        tester,
        appInfo: const AppInfo(
          appVersion: '0.1.0',
          coreVersion: '0.1.0',
          schemaVersion: 1,
        ),
      );
      container.read(localeProvider.notifier).set(AppLanguage.ar);
      container.read(routerProvider).go(section.path);
      await tester.pumpAndSettle();

      final texts = _textsOnScreen(tester);
      expect(texts, contains(section.label(ar)));
      for (final text in texts) {
        // The English option is named in English (M1-19, R3).
        if (section == SettingsSection.language &&
            text == ar.settingsLanguageEnglish) {
          continue;
        }
        expect(_english(text), isEmpty, reason: '"$text" is English');
      }
    });
  }

  testWidgets('in Arabic, the wordmark is still Switchloft (R2)', (
    tester,
  ) async {
    final container = await pumpSwitchloft(tester);
    container.read(localeProvider.notifier).set(AppLanguage.ar);
    await tester.pumpAndSettle();
    expect(
      tester.widget<Text>(find.byKey(const ValueKey('wordmark'))).data,
      'Switchloft',
    );
    expect(
      tester.widget<Text>(find.byKey(const ValueKey('tagline'))).data,
      ar.tagline,
    );
  });

  testWidgets('in Arabic, the rail tooltips are Arabic (R2)', (tester) async {
    final container = await pumpSwitchloft(tester);
    container.read(localeProvider.notifier).set(AppLanguage.ar);
    await tester.pumpAndSettle();
    for (final destination in AppDestination.values) {
      expect(
        find.descendant(
          of: find.byKey(ValueKey<AppDestination>(destination)),
          matching: find.byTooltip(destination.label(ar)),
        ),
        findsOneWidget,
        reason: destination.name,
      );
    }
    expect(ar.navInbox, isNot('Inbox'));
  });

  testWidgets('in Arabic, the core line is Arabic, with the core error as '
      'the core gave it (R2)', (tester) async {
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    final container = await pumpSwitchloft(tester, startError: error);
    container.read(localeProvider.notifier).set(AppLanguage.ar);
    await tester.pumpAndSettle();
    expect(_status(tester), ar.coreError('store', 'disk full'));
    expect(_status(tester), startsWith('خطأ'));
  });

  test('the core line counts servers with the Arabic plural forms (R2)', () {
    expect(ar.coreReady(0), 'النواة جاهزة · لا خوادم');
    expect(ar.coreReady(1), 'النواة جاهزة · خادم واحد');
    expect(ar.coreReady(2), 'النواة جاهزة · خادمان');
    expect(ar.coreReady(3), 'النواة جاهزة · 3 خوادم');
    expect(ar.coreReady(11), 'النواة جاهزة · 11 خادمًا');
    expect(ar.coreReady(100), 'النواة جاهزة · 100 خادم');
  });

  test('the core line counts servers in English (R2)', () {
    final en = lookupAppLocalizations(const Locale('en'));
    expect(en.coreReady(0), 'Core ready · 0 servers');
    expect(en.coreReady(1), 'Core ready · 1 server');
    expect(en.coreReady(2), 'Core ready · 2 servers');
    expect(en.coreStarting, 'Core starting');
    expect(en.coreError('store', 'disk full'), 'Core error: store (disk full)');
  });
}
