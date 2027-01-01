import 'dart:convert';

import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../data/settings_repository.dart';
import 'locale.dart';
import 'privacy.dart';
import 'theme_mode.dart';

part 'startup_settings.g.dart';

/// The theme and the language that the app starts with (spec M1-19, R4),
/// and the privacy switches as they are stored (spec M3-19, R7; spec
/// M3-18, R1).
@immutable
final class StartupSettings {
  /// Theme and language as the system is, and the privacy defaults, unless
  /// given.
  const StartupSettings({
    this.theme = ThemeMode.system,
    this.language = AppLanguage.system,
    this.privacy = const PrivacySettings(),
  });

  /// Reads them from the stored settings, JSON text by key. A theme or
  /// language that is missing or unknown, or isn't JSON, is system; a
  /// privacy switch is its default.
  factory StartupSettings.fromStored(Map<String, String> stored) =>
      StartupSettings(
        theme: themeModeFromStored(_decode(stored[SettingKeys.theme])),
        language: AppLanguage.fromStored(_decode(stored[SettingKeys.language])),
        privacy: PrivacySettings.fromStored(
          keepPhoneNotifications: _decode(
            stored[SettingKeys.keepPhoneNotifications],
          ),
          onlineOnFocus: _decode(stored[SettingKeys.onlineOnFocus]),
          sendReadReceipts: _decode(stored[SettingKeys.sendReadReceipts]),
        ),
      );

  /// The theme.
  final ThemeMode theme;

  /// The language.
  final AppLanguage language;

  /// The privacy switches.
  final PrivacySettings privacy;

  @override
  bool operator ==(Object other) =>
      other is StartupSettings &&
      other.theme == theme &&
      other.language == language &&
      other.privacy == privacy;

  @override
  int get hashCode => Object.hash(theme, language, privacy);

  @override
  String toString() => 'StartupSettings($theme, $language, $privacy)';
}

/// The value of [json], or null when there is none or it isn't JSON.
Object? _decode(String? json) {
  if (json == null) return null;
  try {
    return jsonDecode(json);
  } on FormatException {
    return null;
  }
}

/// What the app starts with. `startSwitchloft` sets what it read from the
/// core before the first frame; without that, both are system.
@Riverpod(keepAlive: true)
StartupSettings startupSettings(Ref ref) => const StartupSettings();

/// Reads the stored theme and language from [core], which has started.
/// When they can't be read, for any reason, both are system.
Future<StartupSettings> readStartupSettings(CoreApi core) async {
  try {
    return StartupSettings.fromStored(await SettingsRepository(core).readAll());
  } on BridgeError catch (error) {
    // The settings say nothing private.
    debugPrint('Switchloft: the settings were not read: ${error.message}');
    return const StartupSettings();
  } on Object catch (error) {
    // Anything else, such as a panic of the bindings: the app still draws
    // its first frame, in the system theme and language (R4).
    debugPrint('Switchloft: the settings were not read: $error');
    return const StartupSettings();
  }
}
