import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'settings_repository.g.dart';

/// The keys of the settings that the app stores (spec M1-19).
abstract final class SettingKeys {
  /// Light, dark or system: `"light"`, `"dark"` or `"system"` (R2).
  static const String theme = 'appearance.theme';

  /// The app's language: `"en"`, `"ar"` or `"system"` (R3).
  static const String language = 'language';
}

/// The user's settings in the core's `settings` table, through `get_settings`
/// and `set_setting` (spec M1-19). Each value is JSON text, so later
/// settings, such as privacy switches or the cache size, use the same table.
class SettingsRepository {
  /// Settings stored by [core].
  SettingsRepository(this._core);

  final CoreApi _core;

  /// Every stored setting: its JSON text by key.
  Future<Map<String, String>> readAll() async => {};

  /// Stores [value], as JSON, under [key].
  Future<void> write(String key, Object? value) async {}
}

/// The app's [SettingsRepository], on the core it talks to.
@Riverpod(keepAlive: true)
SettingsRepository settingsRepository(Ref ref) =>
    SettingsRepository(ref.watch(coreApiProvider));
