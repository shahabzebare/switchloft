import 'package:material_ui/material_ui.dart';

import '../../../core/theme/tokens.dart';

/// The semantic colors of a status (plan §5.5): a connection dot, a status
/// chip.
enum Tone {
  /// It works.
  ok,

  /// It needs attention, or is on its way.
  warn,

  /// It is broken.
  crit,

  /// It is stopped, or not known yet.
  idle;

  /// Its color in [colors].
  Color color(SwitchloftColors colors) => switch (this) {
    ok => colors.ok,
    warn => colors.warn,
    crit => colors.crit,
    idle => colors.idle,
  };

  /// The color of text on its [soft] background in [colors], such as a
  /// chip's label. It meets WCAG AA (4.5:1) there, in both themes: [idle]
  /// does not on the light `idleSoft` (4.37:1), so its text is `ink2`, and
  /// only its dot keeps [color].
  Color ink(SwitchloftColors colors) => switch (this) {
    ok || warn || crit => color(colors),
    idle => colors.ink2,
  };

  /// Its background in [colors], for a chip.
  Color soft(SwitchloftColors colors) => switch (this) {
    ok => colors.okSoft,
    warn => colors.warnSoft,
    crit => colors.critSoft,
    idle => colors.idleSoft,
  };
}
