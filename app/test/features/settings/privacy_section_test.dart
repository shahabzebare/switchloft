// Settings › Privacy (spec M3-19, R7): "Keep phone notifications" and "Show
// me online while Switchloft is focused", as stored, each stored as a JSON
// bool when turned, and one line that says why they exist.
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/routing/router.dart';
import 'package:switchloft/core/widgets/empty_state.dart';
import 'package:switchloft/features/settings/data/settings_repository.dart';
import 'package:switchloft/features/settings/state/privacy.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';
import 'package:switchloft/features/settings/ui/settings_section.dart';

import '../../support/switchloft_app.dart';

final _en = lookupAppLocalizations(const Locale('en'));

Finder _switch(String key) => find.byKey(ValueKey(key));

final _keep = _switch(SettingKeys.keepPhoneNotifications);
final _online = _switch(SettingKeys.onlineOnFocus);

bool _isOn(WidgetTester tester, Finder finder) =>
    tester.widget<SwitchListTile>(finder).value;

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
  test('the switches read their stored JSON, and a missing or odd value is '
      'the default', () {
    expect(
      PrivacySettings.fromStored(),
      const PrivacySettings(keepPhoneNotifications: true, onlineOnFocus: false),
    );
    expect(
      PrivacySettings.fromStored(
        keepPhoneNotifications: false,
        onlineOnFocus: true,
      ),
      const PrivacySettings(keepPhoneNotifications: false, onlineOnFocus: true),
    );
    expect(
      PrivacySettings.fromStored(
        keepPhoneNotifications: 'false',
        onlineOnFocus: 1,
      ),
      const PrivacySettings(),
    );
    expect(
      StartupSettings.fromStored({
        SettingKeys.keepPhoneNotifications: 'false',
        SettingKeys.onlineOnFocus: 'true',
      }).privacy,
      const PrivacySettings(keepPhoneNotifications: false, onlineOnFocus: true),
    );
    expect(
      SettingKeys.keepPhoneNotifications,
      'privacy.keep_phone_notifications',
    );
    expect(SettingKeys.onlineOnFocus, 'privacy.online_on_focus');
  });

  testWidgets('Privacy is no placeholder: it has the two switches and the '
      'line about 90 s', (tester) async {
    await _open(tester, FakeCoreApi());
    expect(find.byType(EmptyState), findsNothing);
    expect(find.text(_en.settingsComingLater), findsNothing);
    expect(
      find.descendant(
        of: _keep,
        matching: find.text(_en.settingsPrivacyKeepPhoneNotifications),
      ),
      findsOneWidget,
    );
    expect(
      find.descendant(
        of: _online,
        matching: find.text(_en.settingsPrivacyOnlineOnFocus),
      ),
      findsOneWidget,
    );
    expect(find.text(_en.settingsPrivacyOnlineNote), findsOneWidget);
    expect(_en.settingsPrivacyOnlineNote, contains('90 seconds'));
  });

  testWidgets('never stored: phone notifications are kept, and online on '
      'focus is off', (tester) async {
    await _open(tester, FakeCoreApi());
    expect(_isOn(tester, _keep), isTrue);
    expect(_isOn(tester, _online), isFalse);
    expect(
      tester.getSemantics(_keep),
      isSemantics(
        label: _en.settingsPrivacyKeepPhoneNotifications,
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

  testWidgets('the switches show what is stored', (tester) async {
    await _open(
      tester,
      FakeCoreApi(),
      privacy: const PrivacySettings(
        keepPhoneNotifications: false,
        onlineOnFocus: true,
      ),
    );
    expect(_isOn(tester, _keep), isFalse);
    expect(_isOn(tester, _online), isTrue);
  });

  testWidgets('turning a switch stores it at once, as a JSON bool', (
    tester,
  ) async {
    final core = FakeCoreApi();
    final container = await _open(tester, core);
    await tester.tap(_keep);
    await tester.pumpAndSettle();
    expect(core.settings, {SettingKeys.keepPhoneNotifications: 'false'});
    expect(_isOn(tester, _keep), isFalse);

    await tester.tap(_online);
    await tester.pumpAndSettle();
    expect(core.settings, {
      SettingKeys.keepPhoneNotifications: 'false',
      SettingKeys.onlineOnFocus: 'true',
    });
    expect(
      container.read(privacySettingsProvider),
      const PrivacySettings(keepPhoneNotifications: false, onlineOnFocus: true),
    );
  });

  testWidgets('a switch takes the keyboard focus and turns with Space', (
    tester,
  ) async {
    final core = FakeCoreApi();
    await _open(tester, core);
    final node = Focus.of(
      tester.element(find.text(_en.settingsPrivacyOnlineOnFocus)),
    );
    for (var i = 0; i < 40 && !node.hasFocus; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
    }
    expect(node.hasFocus, isTrue);
    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.pumpAndSettle();
    expect(core.settings, {SettingKeys.onlineOnFocus: 'true'});
  });

  testWidgets('a switch that could not be stored goes back, and a message '
      'says so', (tester) async {
    final core = FakeCoreApi();
    await _open(tester, core);
    core.nextError = const BridgeError(
      code: ErrorCode.store,
      message: 'disk full',
    );
    await tester.tap(_keep);
    await tester.pumpAndSettle();
    expect(_isOn(tester, _keep), isTrue, reason: 'the core goes by the store');
    expect(core.settings, isEmpty);
    expect(find.text(_en.settingsPrivacySaveFailed), findsOneWidget);
  });
}
