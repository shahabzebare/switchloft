// SettingsRepository wraps get_settings and set_setting (spec M1-19, design
// notes): values are JSON text, and the last choice is the one stored.
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/settings/data/settings_repository.dart';

/// A core whose writes finish only when the test says so.
class _GatedCore extends FakeCoreApi {
  /// One gate per write that has started, in order.
  final List<Completer<void>> gates = [];

  @override
  Future<void> setSetting(String key, String valueJson) async {
    final gate = Completer<void>();
    gates.add(gate);
    await gate.future;
    await super.setSetting(key, valueJson);
  }
}

void main() {
  test('the keys are the ones the spec names (R2, R3)', () {
    expect(SettingKeys.theme, 'appearance.theme');
    expect(SettingKeys.language, 'language');
  });

  test('readAll returns every stored setting as JSON text by key', () async {
    final core = FakeCoreApi(
      settings: {'appearance.theme': '"dark"', 'privacy.receipts': 'true'},
    );
    expect(await SettingsRepository(core).readAll(), {
      'appearance.theme': '"dark"',
      'privacy.receipts': 'true',
    });
  });

  test('write stores the value as JSON text', () async {
    final core = FakeCoreApi();
    final settings = SettingsRepository(core);
    await settings.write(SettingKeys.theme, 'dark');
    await settings.write('storage.cacheMb', 512);
    expect(core.settings, {
      'appearance.theme': '"dark"',
      'storage.cacheMb': '512',
    });
  });

  test('write throws what the core throws', () async {
    final core = FakeCoreApi()
      ..nextError = const BridgeError(code: ErrorCode.store, message: 'full');
    await expectLater(
      SettingsRepository(core).write(SettingKeys.theme, 'dark'),
      throwsA(isA<BridgeError>()),
    );
    expect(core.settings, isEmpty);
  });

  test('the last write wins, even when an earlier one is slow', () async {
    final core = _GatedCore();
    final settings = SettingsRepository(core);
    final first = settings.write(SettingKeys.theme, 'dark');
    final second = settings.write(SettingKeys.theme, 'light');
    // Let every write that can start, start; then finish the newest first.
    await pumpEventQueue();
    while (core.gates.any((gate) => !gate.isCompleted)) {
      core.gates.lastWhere((gate) => !gate.isCompleted).complete();
      await pumpEventQueue();
    }
    await Future.wait([first, second]);
    expect(core.settings, {'appearance.theme': '"light"'});
  });

  test('a failed write does not stop the next one', () async {
    final core = FakeCoreApi()
      ..nextError = const BridgeError(code: ErrorCode.store, message: 'full');
    final settings = SettingsRepository(core);
    final failed = settings.write(SettingKeys.theme, 'dark');
    final next = settings.write(SettingKeys.theme, 'light');
    await expectLater(failed, throwsA(isA<BridgeError>()));
    await next;
    expect(core.settings, {'appearance.theme': '"light"'});
  });
}
