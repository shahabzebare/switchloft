import 'package:material_ui/material_ui.dart';

import '../../../../core/bridge/core_api.dart';
import '../../../../core/l10n/l10n.dart';
import '../../../../core/theme/theme.dart';
import '../../../../core/theme/tokens.dart';

/// What the system line of [message] says (spec M3-11, R6): a localized
/// line for people who joined, left, became admins or stopped being
/// admins, and "Chat update" for any other. The core sends the action and
/// the people's names (SystemDto). Each name is a first-strong isolate, so
/// it reads in its own direction in the line.
String systemLineText(MessageDto message, AppLocalizations l10n) {
  final system = message.system;
  final people = system?.participants ?? const <PersonDto>[];
  if (system == null || people.isEmpty) return l10n.previewSystem;
  final names = people
      .map((person) => '\u2068${person.displayName}\u2069')
      .join(l10n.threadNamesSeparator);
  return switch (system.action) {
    'join' => l10n.threadSystemJoined(names),
    'leave' => l10n.threadSystemLeft(names),
    'promote' => l10n.threadSystemPromoted(people.length, names),
    'demote' => l10n.threadSystemDemoted(people.length, names),
    _ => l10n.previewSystem,
  };
}

/// A system message: a line in the middle of the thread, without a bubble.
class SystemLine extends StatelessWidget {
  /// The line of [message].
  const SystemLine({super.key, required this.message});

  /// The message.
  final MessageDto message;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 24,
        vertical: 4,
      ),
      child: Center(
        child: DecoratedBox(
          decoration: BoxDecoration(
            // Not surface: that is a received bubble's white.
            color: colors.surface2,
            borderRadius: BorderRadius.circular(8),
          ),
          child: Padding(
            padding: const EdgeInsetsDirectional.symmetric(
              horizontal: 10,
              vertical: 4,
            ),
            child: Text(
              systemLineText(message, context.l10n),
              textAlign: TextAlign.center,
              style: TextStyle(
                fontFamily: SwitchloftFonts.ui,
                fontFamilyFallback: const [SwitchloftFonts.arabic],
                fontSize: 12.5,
                height: 1.3,
                color: colors.ink2,
              ),
            ),
          ),
        ),
      ),
    );
  }
}
