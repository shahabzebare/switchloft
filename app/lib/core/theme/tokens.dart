import 'package:material_ui/material_ui.dart';

// Switchloft's design tokens (spec M1-17, R5 and R6; plan §5.5). The values
// come from the blueprint prototype; brand/README.md has the brand colors.

/// The font families bundled with the app (pubspec.yaml, brand/README.md).
abstract final class SwitchloftFonts {
  /// Interface and body text.
  static const String ui = 'Inter';

  /// Arabic script, as the fallback of [ui]: Inter has no Arabic letters.
  static const String arabic = 'NotoSansArabic';

  /// Headings and the wordmark. Only its ExtraBold (800) is bundled.
  static const String heading = 'BricolageGrotesque';

  /// IDs, JSON and code.
  static const String mono = 'JetBrainsMono';
}

/// Switchloft's colors, one instance per theme: [light] and [dark].
///
/// Widgets read them with `context.colors` (core/theme/theme.dart), never as
/// raw colors.
@immutable
class SwitchloftColors extends ThemeExtension<SwitchloftColors> {
  /// A palette. The app uses [light] and [dark].
  const SwitchloftColors({
    required this.bg,
    required this.surface,
    required this.surface2,
    required this.surface3,
    required this.line,
    required this.line2,
    required this.ink,
    required this.ink2,
    required this.ink3,
    required this.accent,
    required this.accent2,
    required this.accentSoft,
    required this.onAccent,
    required this.ok,
    required this.okSoft,
    required this.warn,
    required this.warnSoft,
    required this.crit,
    required this.critSoft,
    required this.idle,
    required this.idleSoft,
    required this.info,
    required this.infoSoft,
    required this.chatBg,
    required this.bubbleIn,
    required this.bubbleOut,
    required this.tick,
    required this.sessions,
  });

  /// The window's background.
  final Color bg;

  /// Panes, lists and cards.
  final Color surface;

  /// The rail, headers, and what is hovered on [surface].
  final Color surface2;

  /// What is hovered on [surface2].
  final Color surface3;

  /// Borders and dividers.
  final Color line;

  /// Stronger borders, such as a button's.
  final Color line2;

  /// Text.
  final Color ink;

  /// Secondary text.
  final Color ink2;

  /// Muted text and icons.
  final Color ink3;

  /// Buttons, links and what is selected.
  final Color accent;

  /// [accent] when hovered or pressed.
  final Color accent2;

  /// The background of what is selected.
  final Color accentSoft;

  /// Text and icons on [accent].
  final Color onAccent;

  /// Something works: a status chip or dot.
  final Color ok;

  /// The background of an [ok] chip.
  final Color okSoft;

  /// Something needs attention.
  final Color warn;

  /// The background of a [warn] chip.
  final Color warnSoft;

  /// Something is broken.
  final Color crit;

  /// The background of a [crit] chip.
  final Color critSoft;

  /// Something is stopped or not known yet.
  final Color idle;

  /// The background of an [idle] chip.
  final Color idleSoft;

  /// Something to know about.
  final Color info;

  /// The background of an [info] chip.
  final Color infoSoft;

  /// A thread's background.
  final Color chatBg;

  /// A received message's bubble.
  final Color bubbleIn;

  /// A sent message's bubble.
  final Color bubbleOut;

  /// The read ticks of a sent message.
  final Color tick;

  /// The six session colors, c1 to c6, that tell numbers apart. None of them
  /// is a teal green, so they never clash with the brand (brand/README.md).
  final List<Color> sessions;

  /// The light theme's palette.
  static const SwitchloftColors light = _unset;

  /// The dark theme's palette.
  static const SwitchloftColors dark = _unset;

  static const SwitchloftColors _unset = SwitchloftColors(
    bg: Color(0x00000000),
    surface: Color(0x00000000),
    surface2: Color(0x00000000),
    surface3: Color(0x00000000),
    line: Color(0x00000000),
    line2: Color(0x00000000),
    ink: Color(0x00000000),
    ink2: Color(0x00000000),
    ink3: Color(0x00000000),
    accent: Color(0x00000000),
    accent2: Color(0x00000000),
    accentSoft: Color(0x00000000),
    onAccent: Color(0x00000000),
    ok: Color(0x00000000),
    okSoft: Color(0x00000000),
    warn: Color(0x00000000),
    warnSoft: Color(0x00000000),
    crit: Color(0x00000000),
    critSoft: Color(0x00000000),
    idle: Color(0x00000000),
    idleSoft: Color(0x00000000),
    info: Color(0x00000000),
    infoSoft: Color(0x00000000),
    chatBg: Color(0x00000000),
    bubbleIn: Color(0x00000000),
    bubbleOut: Color(0x00000000),
    tick: Color(0x00000000),
    sessions: [],
  );

  /// The palette for [brightness].
  static SwitchloftColors of(Brightness brightness) => light;

  @override
  SwitchloftColors copyWith({
    Color? bg,
    Color? surface,
    Color? surface2,
    Color? surface3,
    Color? line,
    Color? line2,
    Color? ink,
    Color? ink2,
    Color? ink3,
    Color? accent,
    Color? accent2,
    Color? accentSoft,
    Color? onAccent,
    Color? ok,
    Color? okSoft,
    Color? warn,
    Color? warnSoft,
    Color? crit,
    Color? critSoft,
    Color? idle,
    Color? idleSoft,
    Color? info,
    Color? infoSoft,
    Color? chatBg,
    Color? bubbleIn,
    Color? bubbleOut,
    Color? tick,
    List<Color>? sessions,
  }) => this;

  @override
  SwitchloftColors lerp(
    covariant ThemeExtension<SwitchloftColors>? other,
    double t,
  ) => this;
}
