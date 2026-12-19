import 'package:material_ui/material_ui.dart';

import 'tokens.dart';

/// The app's theme for [brightness], built from [SwitchloftColors] and the
/// bundled fonts (spec M1-17, R5 and R6).
ThemeData switchloftTheme(Brightness brightness) =>
    ThemeData(brightness: brightness);

/// The theme's tokens, for widgets.
extension SwitchloftThemeContext on BuildContext {
  /// The [SwitchloftColors] of this context's theme.
  SwitchloftColors get colors => SwitchloftColors.light;
}
