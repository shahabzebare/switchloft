import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'theme_mode.g.dart';

/// What `appearance.theme` holds for [mode] (spec M1-19, R2).
String storedThemeMode(ThemeMode mode) => '';

/// The mode that a stored `appearance.theme` value means: system for one
/// that is missing or unknown (spec M1-19, R4).
ThemeMode themeModeFromStored(Object? value) => ThemeMode.system;

/// Light, dark, or as the system is (spec M1-17, R7): `themeModeProvider`.
/// The app starts with [ThemeMode.system]; #39 stores the choice.
@Riverpod(keepAlive: true)
class ThemeModeNotifier extends _$ThemeModeNotifier {
  @override
  ThemeMode build() => ThemeMode.system;

  /// Switches the app to [mode].
  void set(ThemeMode mode) => state = mode;

  /// The user's choice (spec M1-19, R2).
  Future<void> choose(ThemeMode mode) async {}
}
