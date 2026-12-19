import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../data/settings_repository.dart';
import 'startup_settings.dart';

part 'theme_mode.g.dart';

/// What `appearance.theme` holds for [mode] (spec M1-19, R2).
String storedThemeMode(ThemeMode mode) => switch (mode) {
  ThemeMode.system => 'system',
  ThemeMode.light => 'light',
  ThemeMode.dark => 'dark',
};

/// The mode that a stored `appearance.theme` value means: system for one
/// that is missing or unknown (spec M1-19, R4).
ThemeMode themeModeFromStored(Object? value) => switch (value) {
  'light' => ThemeMode.light,
  'dark' => ThemeMode.dark,
  _ => ThemeMode.system,
};

/// Light, dark, or as the system is (spec M1-17, R7): `themeModeProvider`.
/// It starts with the stored theme (spec M1-19, R4).
@Riverpod(keepAlive: true)
class ThemeModeNotifier extends _$ThemeModeNotifier {
  @override
  ThemeMode build() => ref.watch(startupSettingsProvider).theme;

  /// Switches the app to [mode] for this run, without storing it. The
  /// user's choice goes through [choose].
  void set(ThemeMode mode) => state = mode;

  /// The user's choice (spec M1-19, R2): switches the app to [mode] at once,
  /// then stores it as `appearance.theme`. Throws the core's `BridgeError`
  /// when it can't be stored; the app keeps [mode] until it quits.
  Future<void> choose(ThemeMode mode) {
    state = mode;
    return ref
        .read(settingsRepositoryProvider)
        .write(SettingKeys.theme, storedThemeMode(mode));
  }
}
