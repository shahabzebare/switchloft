import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'theme_mode.g.dart';

/// Light, dark, or as the system is (spec M1-17, R7): `themeModeProvider`.
/// The app starts with [ThemeMode.system]; #39 stores the choice.
@Riverpod(keepAlive: true)
class ThemeModeNotifier extends _$ThemeModeNotifier {
  @override
  ThemeMode build() => ThemeMode.system;

  /// Switches the app to [mode].
  void set(ThemeMode mode) => state = mode;
}
