import 'package:material_ui/material_ui.dart';

import 'emoji_font.dart';
import 'tokens.dart';

/// The app's theme for [brightness], built from [SwitchloftColors] and the
/// bundled fonts (spec M1-17, R5 and R6; plan §5.5).
///
/// Text is Inter, with Noto Sans Arabic for Arabic letters and, on Windows,
/// the bundled flags font for emoji (spec P0-13, R4). Headings are Bricolage
/// Grotesque ExtraBold.
ThemeData switchloftTheme(Brightness brightness) {
  final colors = SwitchloftColors.of(brightness);
  final base = ThemeData(
    brightness: brightness,
    colorScheme: _colorScheme(colors, brightness),
    scaffoldBackgroundColor: colors.bg,
    canvasColor: colors.bg,
    dividerColor: colors.line,
    dividerTheme: DividerThemeData(color: colors.line, thickness: 1, space: 1),
    fontFamily: SwitchloftFonts.ui,
    fontFamilyFallback: [SwitchloftFonts.arabic, ...emojiFontFallback()],
    extensions: [colors],
  );
  TextStyle? heading(TextStyle? style) => style?.copyWith(
    fontFamily: SwitchloftFonts.heading,
    fontWeight: FontWeight.w800,
  );
  final text = base.textTheme;
  return base.copyWith(
    textTheme: text.copyWith(
      displayLarge: heading(text.displayLarge),
      displayMedium: heading(text.displayMedium),
      displaySmall: heading(text.displaySmall),
      headlineLarge: heading(text.headlineLarge),
      headlineMedium: heading(text.headlineMedium),
      headlineSmall: heading(text.headlineSmall),
    ),
  );
}

/// Material's roles, from the tokens.
ColorScheme _colorScheme(SwitchloftColors colors, Brightness brightness) =>
    ColorScheme(
      brightness: brightness,
      primary: colors.accent,
      onPrimary: colors.onAccent,
      primaryContainer: colors.accentSoft,
      onPrimaryContainer: colors.accent2,
      secondary: colors.accent2,
      onSecondary: colors.onAccent,
      tertiary: colors.info,
      onTertiary: colors.onAccent,
      error: colors.crit,
      onError: colors.onAccent,
      errorContainer: colors.critSoft,
      onErrorContainer: colors.crit,
      surface: colors.surface,
      onSurface: colors.ink,
      onSurfaceVariant: colors.ink2,
      surfaceContainerLowest: colors.surface,
      surfaceContainerLow: colors.surface,
      surfaceContainer: colors.surface2,
      surfaceContainerHigh: colors.surface2,
      surfaceContainerHighest: colors.surface3,
      outline: colors.line2,
      outlineVariant: colors.line,
      inverseSurface: colors.ink,
      onInverseSurface: colors.surface,
    );

/// The theme's tokens, for widgets.
extension SwitchloftThemeContext on BuildContext {
  /// The [SwitchloftColors] of this context's theme. A theme without them
  /// gets the palette of its brightness.
  SwitchloftColors get colors {
    final theme = Theme.of(this);
    return theme.extension<SwitchloftColors>() ??
        SwitchloftColors.of(theme.brightness);
  }
}
