// Settings › Privacy (spec M3-19, R7): "Keep phone notifications" and "Show
// me online while Switchloft is focused", as stored, each stored as a JSON
// bool when turned, and one line that says why they exist.
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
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

const _diskFull = BridgeError(code: ErrorCode.store, message: 'disk full');

/// A core whose writes go as a test says: each write fails with the next
/// of [failures], or is stored when that is null.
class _FlakyCore extends FakeCoreApi {
  _FlakyCore(this.failures);

  final List<Object?> failures;

  @override
  Future<void> setSetting(String key, String valueJson) async {
    final failure = failures.isEmpty ? null : failures.removeAt(0);
    if (failure != null) throw failure;
    await super.setSetting(key, valueJson);
  }
}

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

  testWidgets('a write that fails with something other than the core\'s '
      'error goes back too, and the message says so', (tester) async {
    final logged = <String>[];
    final print = debugPrint;
    debugPrint = (message, {wrapWidth}) => logged.add('$message');
    addTearDown(() => debugPrint = print);
    final core = _FlakyCore([StateError('what the error says')]);
    await _open(tester, core);
    await tester.tap(_keep);
    await tester.pumpAndSettle();
    expect(_isOn(tester, _keep), isTrue, reason: 'the core goes by the store');
    expect(core.settings, isEmpty);
    expect(find.text(_en.settingsPrivacySaveFailed), findsOneWidget);
    expect(logged, hasLength(1));
    expect(logged.single, contains('StateError'));
    expect(logged.single, isNot(contains('what the error says')));
  });

  group('two quick turns of a switch, while a write fails, leave it showing '
      'what is stored', () {
    // "Keep phone notifications" is on, as never stored. The second turn
    // comes before the first write ends. When it gives the same value, the
    // switch had not been drawn again in between.
    final cases = [
      (turns: [false, false], failures: [_diskFull, null], stored: false),
      (turns: [false, false], failures: [null, _diskFull], stored: false),
      (turns: [false, true], failures: [_diskFull, null], stored: true),
      (turns: [false, true], failures: [_diskFull, _diskFull], stored: true),
      (turns: [false, true], failures: [null, _diskFull], stored: false),
    ];
    for (final (:turns, :failures, :stored) in cases) {
      final writes = [for (final f in failures) f == null ? 'ok' : 'fails'];
      final name =
          'turned to ${turns.join(' then ')}, the writes '
          '${writes.join(' and ')}: it shows $stored';
      test(name, () async {
        final core = _FlakyCore([...failures]);
        final container = ProviderContainer(
          overrides: [coreApiProvider.overrideWithValue(core)],
        );
        addTearDown(container.dispose);
        final notifier = container.read(privacySettingsProvider.notifier);
        final written = [
          for (final turn in turns)
            notifier
                .setKeepPhoneNotifications(turn)
                .then((_) => true, onError: (Object _) => false),
        ];
        expect(await Future.wait(written), [
          for (final f in failures) f == null,
        ]);
        final json = core.settings[SettingKeys.keepPhoneNotifications];
        expect(json ?? 'true', '$stored', reason: 'the store');
        expect(
          container.read(privacySettingsProvider).keepPhoneNotifications,
          stored,
          reason: 'the switch',
        );
      });
    }
  });
}
