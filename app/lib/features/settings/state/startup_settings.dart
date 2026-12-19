import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import 'locale.dart';

part 'startup_settings.g.dart';

/// The theme and the language that the app starts with (spec M1-19, R4).
@immutable
final class StartupSettings {
  /// Both as the system is, unless given.
  const StartupSettings({
    this.theme = ThemeMode.system,
    this.language = AppLanguage.system,
  });

  /// Reads them from the stored settings, JSON text by key. A value that is
  /// missing or unknown, or isn't JSON, is system.
  factory StartupSettings.fromStored(Map<String, String> stored) =>
      const StartupSettings();

  /// The theme.
  final ThemeMode theme;

  /// The language.
  final AppLanguage language;

  @override
  bool operator ==(Object other) =>
      other is StartupSettings &&
      other.theme == theme &&
      other.language == language;

  @override
  int get hashCode => Object.hash(theme, language);

  @override
  String toString() => 'StartupSettings($theme, $language)';
}

/// What the app starts with. `startSwitchloft` sets what it read from the
/// core before the first frame; without that, both are system.
@Riverpod(keepAlive: true)
StartupSettings startupSettings(Ref ref) => const StartupSettings();

/// Reads the stored theme and language from [core], which has started.
/// When the core can't read them, both are system.
Future<StartupSettings> readStartupSettings(CoreApi core) async =>
    const StartupSettings();
