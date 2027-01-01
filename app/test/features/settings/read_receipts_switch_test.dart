// Settings › Privacy › "Send read receipts" (spec M3-18, R1, AC1): on as
// never stored, with its one line about what off means, stored as a JSON
// bool through the settings API when turned, and back where it was when
// that fails.
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/features/settings/data/settings_repository.dart';
import 'package:switchloft/features/settings/state/privacy.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

import '../../support/switchloft_app.dart';

final _en = lookupAppLocalizations(const Locale('en'));

final _receipts = find.byKey(const ValueKey(SettingKeys.sendReadReceipts));

bool _isOn(WidgetTester tester) =>
    tester.widget<SwitchListTile>(_receipts).value;

/// Opens Settings › Privacy on [core], with [privacy] as stored.
Future<ProviderContainer> _open(
  WidgetTester tester,
  FakeCoreApi core, {
  PrivacySettings privacy = const PrivacySettings(),
}) async {
  final container = await pumpSwitchloft(
    tester,
    core: core,
    startup: StartupSettings(privacy: privacy),
  );
  container.read(routerProvider).go(SettingsSection.privacy.path);
  await tester.pumpAndSettle();
  return container;
}

void main() {
  test('the setting reads its stored JSON, and a missing or odd value is '
      'on', () {
    expect(SettingKeys.sendReadReceipts, 'privacy.send_read_receipts');
    expect(PrivacySettings.fromStored().sendReadReceipts, isTrue);
    expect(
      PrivacySettings.fromStored(sendReadReceipts: false).sendReadReceipts,
      isFalse,
    );
    expect(
      PrivacySettings.fromStored(sendReadReceipts: 'false').sendReadReceipts,
      isTrue,
    );
    expect(
      StartupSettings.fromStored({SettingKeys.sendReadReceipts: 'false'})
          .privacy,
      const PrivacySettings(sendReadReceipts: false),
    );
  });

  testWidgets('Privacy has "Send read receipts", on as never stored, with '
      'its line about what off means', (tester) async {
    await _open(tester, FakeCoreApi());
    expect(
      find.descendant(
        of: _receipts,
        matching: find.text(_en.settingsPrivacySendReadReceipts),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: _receipts,
        matching: find.text(_en.settingsPrivacySendReadReceiptsNote),
      ),
      findsOneWidget,
    );
    expect(_en.settingsPrivacySendReadReceiptsNote, contains('unread'));
    expect(_en.settingsPrivacySendReadReceiptsNote, contains('blue ticks'));
    expect(_isOn(tester), isTrue);
    expect(
      tester.getSemantics(_receipts),
      isSemantics(
        label:
            '${_en.settingsPrivacySendReadReceipts}\n'
            '${_en.settingsPrivacySendReadReceiptsNote}',
        hasToggledState: true,
        isToggled: true,
        isEnabled: true,
        hasEnabledState: true,
        isFocusable: true,
        hasTapAction: true,
        hasFocusAction: true,
      ),
    );
  });

  testWidgets('it shows what is stored', (tester) async {
    await _open(
      tester,
      FakeCoreApi(),
      privacy: const PrivacySettings(sendReadReceipts: false),
    );
    expect(_isOn(tester), isFalse);
  });

  testWidgets('turning it stores it through the settings API, as a JSON '
      'bool, and the other switches stay', (tester) async {
    final core = FakeCoreApi();
    final container = await _open(tester, core);
    await tester.ensureVisible(_receipts);
    await tester.tap(_receipts);
    await tester.pumpAndSettle();
    expect(core.settings, {SettingKeys.sendReadReceipts: 'false'});
    expect(_isOn(tester), isFalse);
    expect(
      container.read(privacySettingsProvider),
      const PrivacySettings(sendReadReceipts: false),
    );

    await tester.tap(_receipts);
    await tester.pumpAndSettle();
    expect(core.settings, {SettingKeys.sendReadReceipts: 'true'});
    expect(_isOn(tester), isTrue);
  });

  testWidgets('it takes the keyboard focus and turns with Space', (
    tester,
  ) async {
    final core = FakeCoreApi();
    await _open(tester, core);
    final node = Focus.of(
      tester.element(find.text(_en.settingsPrivacySendReadReceipts)),
    );
    for (var i = 0; i < 40 && !node.hasFocus; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    expect(node.hasFocus, isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.pumpAndSettle();
    expect(core.settings, {SettingKeys.sendReadReceipts: 'false'});
  });

  testWidgets('when it could not be stored it goes back, and a message says '
      'so', (tester) async {
    final core = FakeCoreApi();
    await _open(tester, core);
    core.nextError = const BridgeError(
      code: ErrorCode.store,
      message: 'disk full',
    );
    await tester.ensureVisible(_receipts);
    await tester.tap(_receipts);
    await tester.pumpAndSettle();
    expect(_isOn(tester), isTrue, reason: 'the core goes by the store');
    expect(core.settings, isEmpty);
    expect(find.text(_en.settingsPrivacySaveFailed), findsOneWidget);
  });
}
