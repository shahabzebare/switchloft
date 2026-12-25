import 'package:material_ui/material_ui.dart';

import '../../../core/theme/tokens.dart';

/// A session's color (brand/README.md): one of the six session colors, or
/// [SwitchloftColors.idle] for a session without one.
Color sessionColor(SwitchloftColors colors, int? index) =>
    index != null && index >= 0 && index < colors.sessions.length
    ? colors.sessions[index]
    : colors.idle;
