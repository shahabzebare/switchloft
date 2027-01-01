import 'package:flutter/foundation.dart' show listEquals;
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

/// Switchloft's sizes that more than one widget, or a list's layout, relies
/// on.
abstract final class SwitchloftSizes {
  /// The height of one row of the inbox's chat list (spec M3-09, R2): the
  /// list's fixed `itemExtent`, so it never measures a row.
  static const double chatRow = 72;

  /// The width of the inbox's chat list pane (spec M3-09, R1).
  static const double chatListPane = 360;

  /// The width of the inbox's details drawer when it is open (spec M3-09,
  /// R1).
  static const double detailsDrawer = 320;
}

/// What the text and icons on one kind of message bubble are drawn in
/// (spec M3-11, R12). Each text color reaches WCAG AA, 4.5:1, on [bubble],
/// and the quote's colors also on [quote]: `bubble_contrast_test.dart`
/// checks them all.
@immutable
class BubbleInk {
  /// The colors on a bubble of color [bubble].
  const BubbleInk({
    required this.bubble,
    required this.body,
    required this.meta,
    required this.link,
    required this.mention,
    required this.tickRead,
    required this.tickError,
  });

  /// The bubble itself: [SwitchloftColors.bubbleIn] or
  /// [SwitchloftColors.bubbleOut].
  final Color bubble;

  /// The message's text.
  final Color body;

  /// The time, the "Edited" label, the deleted placeholder, a quote's text
  /// and the grey ticks.
  final Color meta;

  /// A link in the text.
  final Color link;

  /// A mention in the text, and a quote's sender.
  final Color mention;

  /// The blue ticks of a message that was read.
  final Color tickRead;

  /// The mark of a message that failed to send.
  final Color tickError;

  /// A quote's background: [body] at 6 % over [bubble].
  Color get quote => Color.alphaBlend(body.withValues(alpha: 0.06), bubble);
}

/// The colors of message bubbles (spec M3-11, R9 and R12). Not in
/// [SwitchloftColors]: spec M1-17's table has no bubble text colors.
abstract final class SwitchloftBubbleColors {
  /// The colors on a received bubble, light theme.
  static const BubbleInk lightIn = BubbleInk(
    bubble: Color(0xFFFFFFFF),
    body: Color(0xFF111B21),
    meta: Color(0xFF3B4A54),
    link: Color(0xFF0275A8),
    mention: Color(0xFF006B58),
    tickRead: Color(0xFF1A8FD0),
    tickError: Color(0xFFBE2F2F),
  );

  /// The colors on a sent bubble, light theme.
  static const BubbleInk lightOut = BubbleInk(
    bubble: Color(0xFFD9FDD3),
    body: Color(0xFF111B21),
    meta: Color(0xFF3B4A54),
    link: Color(0xFF0275A8),
    mention: Color(0xFF006B58),
    tickRead: Color(0xFF1A8FD0),
    tickError: Color(0xFFBE2F2F),
  );

  /// The colors on a received bubble, dark theme.
  static const BubbleInk darkIn = BubbleInk(
    bubble: Color(0xFF202C33),
    body: Color(0xFFE9EDEF),
    meta: Color(0xFFAEBAC1),
    link: Color(0xFF53BDEB),
    mention: Color(0xFF06CF9C),
    tickRead: Color(0xFF53BDEB),
    tickError: Color(0xFFF27474),
  );

  /// The colors on a sent bubble, dark theme.
  static const BubbleInk darkOut = BubbleInk(
    bubble: Color(0xFF005C4B),
    body: Color(0xFFE9EDEF),
    meta: Color(0xFFCCD3D8),
    link: Color(0xFF81CFF0),
    mention: Color(0xFF8DE3C9),
    tickRead: Color(0xFF53BDEB),
    tickError: Color(0xFFF8B4B4),
  );

  /// The colors on a bubble: a sent one when [outgoing].
  static BubbleInk of(Brightness brightness, {required bool outgoing}) =>
      switch ((brightness, outgoing)) {
        (Brightness.light, false) => lightIn,
        (Brightness.light, true) => lightOut,
        (Brightness.dark, false) => darkIn,
        (Brightness.dark, true) => darkOut,
      };

  /// The colors of senders' names on received bubbles in a group (R9):
  /// red, orange, amber, olive, blue, indigo, violet and pink. No teal
  /// green, so a name never reads as the brand's accent.
  static const List<Color> sendersLight = [
    Color(0xFFD04339),
    Color(0xFFB05F2A),
    Color(0xFF917022),
    Color(0xFF49831F),
    Color(0xFF2A7AB3),
    Color(0xFF6262DA),
    Color(0xFFAE42D2),
    Color(0xFFD03688),
  ];

  /// [sendersLight] for the dark theme, in the same order.
  static const List<Color> sendersDark = [
    Color(0xFFDD746D),
    Color(0xFFD37D43),
    Color(0xFFB68C2B),
    Color(0xFF5BA427),
    Color(0xFF4699D4),
    Color(0xFF8A8AE3),
    Color(0xFFC372DE),
    Color(0xFFDD6DA8),
  ];

  /// The names' colors for [brightness].
  static List<Color> senders(Brightness brightness) => switch (brightness) {
    Brightness.light => sendersLight,
    Brightness.dark => sendersDark,
  };

  /// A link in a bubble, for [brightness]: the P0-10 spike's colors.
  static Color link(Brightness brightness) => switch (brightness) {
    Brightness.light => const Color(0xFF027EB5),
    Brightness.dark => const Color(0xFF53BDEB),
  };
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
  static const SwitchloftColors light = SwitchloftColors(
    bg: Color(0xFFF0F2F5),
    surface: Color(0xFFFFFFFF),
    surface2: Color(0xFFE9EDEF),
    surface3: Color(0xFFDDE3E6),
    line: Color(0xFFD1D7DB),
    line2: Color(0xFFBCC5CA),
    ink: Color(0xFF111B21),
    ink2: Color(0xFF3B4A54),
    ink3: Color(0xFF5A6A74),
    accent: Color(0xFF008069),
    accent2: Color(0xFF006B58),
    accentSoft: Color(0xFFEDF8F4),
    onAccent: Color(0xFFFFFFFF),
    ok: Color(0xFF11784A),
    okSoft: Color(0xFFDCF2E5),
    warn: Color(0xFF8F5D00),
    warnSoft: Color(0xFFFAEDCF),
    crit: Color(0xFFBE2F2F),
    critSoft: Color(0xFFFAE1E1),
    idle: Color(0xFF626A7F),
    idleSoft: Color(0xFFE5E7EE),
    info: Color(0xFF0B6EB0),
    infoSoft: Color(0xFFE1EFF9),
    chatBg: Color(0xFFEFEAE2),
    bubbleIn: Color(0xFFFFFFFF),
    bubbleOut: Color(0xFFD9FDD3),
    tick: Color(0xFF1A8FD0),
    sessions: [
      Color(0xFF3F5BE8),
      Color(0xFFC23A7B),
      Color(0xFFBE6516),
      Color(0xFF0E7AA6),
      Color(0xFF7646CB),
      Color(0xFF4A8228),
    ],
  );

  /// The dark theme's palette. Its [idleSoft] is half transparent, as in the
  /// blueprint (`#22273280`).
  static const SwitchloftColors dark = SwitchloftColors(
    bg: Color(0xFF0B141A),
    surface: Color(0xFF111B21),
    surface2: Color(0xFF1A252C),
    surface3: Color(0xFF233139),
    line: Color(0xFF222E35),
    line2: Color(0xFF34434C),
    ink: Color(0xFFE9EDEF),
    ink2: Color(0xFFAEBAC1),
    ink3: Color(0xFF8D9DA7),
    accent: Color(0xFF00A884),
    accent2: Color(0xFF06CF9C),
    accentSoft: Color(0xFF0B2B26),
    onAccent: Color(0xFF0B141A),
    ok: Color(0xFF4BCB8E),
    okSoft: Color(0xFF11301F),
    warn: Color(0xFFEBB24E),
    warnSoft: Color(0xFF33270E),
    crit: Color(0xFFF27474),
    critSoft: Color(0xFF3A1818),
    idle: Color(0xFF959DB2),
    idleSoft: Color(0x80222732),
    info: Color(0xFF53BDEB),
    infoSoft: Color(0xFF0E2A38),
    chatBg: Color(0xFF0B141A),
    bubbleIn: Color(0xFF202C33),
    bubbleOut: Color(0xFF005C4B),
    tick: Color(0xFF53BDEB),
    sessions: [
      Color(0xFF8399FF),
      Color(0xFFEE7AB1),
      Color(0xFFF0A257),
      Color(0xFF4CB8E6),
      Color(0xFFB28DF4),
      Color(0xFF8CC665),
    ],
  );

  /// The palette for [brightness].
  static SwitchloftColors of(Brightness brightness) => switch (brightness) {
    Brightness.light => light,
    Brightness.dark => dark,
  };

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
  }) => SwitchloftColors(
    bg: bg ?? this.bg,
    surface: surface ?? this.surface,
    surface2: surface2 ?? this.surface2,
    surface3: surface3 ?? this.surface3,
    line: line ?? this.line,
    line2: line2 ?? this.line2,
    ink: ink ?? this.ink,
    ink2: ink2 ?? this.ink2,
    ink3: ink3 ?? this.ink3,
    accent: accent ?? this.accent,
    accent2: accent2 ?? this.accent2,
    accentSoft: accentSoft ?? this.accentSoft,
    onAccent: onAccent ?? this.onAccent,
    ok: ok ?? this.ok,
    okSoft: okSoft ?? this.okSoft,
    warn: warn ?? this.warn,
    warnSoft: warnSoft ?? this.warnSoft,
    crit: crit ?? this.crit,
    critSoft: critSoft ?? this.critSoft,
    idle: idle ?? this.idle,
    idleSoft: idleSoft ?? this.idleSoft,
    info: info ?? this.info,
    infoSoft: infoSoft ?? this.infoSoft,
    chatBg: chatBg ?? this.chatBg,
    bubbleIn: bubbleIn ?? this.bubbleIn,
    bubbleOut: bubbleOut ?? this.bubbleOut,
    tick: tick ?? this.tick,
    sessions: sessions ?? this.sessions,
  );

  @override
  SwitchloftColors lerp(
    covariant ThemeExtension<SwitchloftColors>? other,
    double t,
  ) {
    if (other is! SwitchloftColors) return this;
    // Color.lerp gives a color whenever both colors are there.
    Color mix(Color a, Color b) => Color.lerp(a, b, t) ?? b;
    return SwitchloftColors(
      bg: mix(bg, other.bg),
      surface: mix(surface, other.surface),
      surface2: mix(surface2, other.surface2),
      surface3: mix(surface3, other.surface3),
      line: mix(line, other.line),
      line2: mix(line2, other.line2),
      ink: mix(ink, other.ink),
      ink2: mix(ink2, other.ink2),
      ink3: mix(ink3, other.ink3),
      accent: mix(accent, other.accent),
      accent2: mix(accent2, other.accent2),
      accentSoft: mix(accentSoft, other.accentSoft),
      onAccent: mix(onAccent, other.onAccent),
      ok: mix(ok, other.ok),
      okSoft: mix(okSoft, other.okSoft),
      warn: mix(warn, other.warn),
      warnSoft: mix(warnSoft, other.warnSoft),
      crit: mix(crit, other.crit),
      critSoft: mix(critSoft, other.critSoft),
      idle: mix(idle, other.idle),
      idleSoft: mix(idleSoft, other.idleSoft),
      info: mix(info, other.info),
      infoSoft: mix(infoSoft, other.infoSoft),
      chatBg: mix(chatBg, other.chatBg),
      bubbleIn: mix(bubbleIn, other.bubbleIn),
      bubbleOut: mix(bubbleOut, other.bubbleOut),
      tick: mix(tick, other.tick),
      sessions: [
        for (var i = 0; i < sessions.length && i < other.sessions.length; i++)
          mix(sessions[i], other.sessions[i]),
      ],
    );
  }

  List<Object> get _values => [
    bg,
    surface,
    surface2,
    surface3,
    line,
    line2,
    ink,
    ink2,
    ink3,
    accent,
    accent2,
    accentSoft,
    onAccent,
    ok,
    okSoft,
    warn,
    warnSoft,
    crit,
    critSoft,
    idle,
    idleSoft,
    info,
    infoSoft,
    chatBg,
    bubbleIn,
    bubbleOut,
    tick,
    ...sessions,
  ];

  @override
  bool operator ==(Object other) =>
      other is SwitchloftColors && listEquals(_values, other._values);

  @override
  int get hashCode => Object.hashAll(_values);
}
