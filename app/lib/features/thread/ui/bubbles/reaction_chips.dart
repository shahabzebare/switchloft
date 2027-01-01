import 'package:material_ui/material_ui.dart';

import '../../../../core/bridge/core_api.dart';
import '../../../../core/l10n/l10n.dart';
import '../../../../core/theme/theme.dart';
import 'bubble_style.dart';

/// Who reacted with [reaction], for its tooltip: "You" first when the
/// account did, then the others as the core names them.
String reactorNames(ReactionDto reaction, AppLocalizations l10n) => [
  if (reaction.mine) l10n.threadYou,
  for (final person in reaction.people) person.displayName,
].join(l10n.threadNamesSeparator);

/// A message's reactions, under its bubble (spec M3-11, R7): a chip for
/// each emoji with its count, highlighted when the account reacted with
/// it, with a tooltip that lists who did.
class ReactionChips extends StatelessWidget {
  /// The chips of message [pk]'s [reactions].
  const ReactionChips({super.key, required this.pk, required this.reactions});

  /// The message's row id, for the chips' keys.
  final int pk;

  /// One per emoji, in the order they first came.
  final List<ReactionDto> reactions;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final style = bubbleTextStyle(context)
        .copyWith(fontSize: 12.5, height: 1.2, color: colors.ink2);
    return Wrap(
      spacing: 4,
      runSpacing: 4,
      children: [
        for (final reaction in reactions)
          Tooltip(
            message: reactorNames(reaction, l10n),
            child: DecoratedBox(
              key: ValueKey('reaction-$pk-${reaction.emoji}'),
              decoration: BoxDecoration(
                color: reaction.mine ? colors.accentSoft : colors.surface,
                border: Border.all(
                  color: reaction.mine ? colors.accent : colors.line,
                ),
                borderRadius: BorderRadius.circular(12),
              ),
              child: Padding(
                padding: const EdgeInsetsDirectional.symmetric(
                  horizontal: 7,
                  vertical: 2,
                ),
                child: Text(
                  '${reaction.emoji} ${reaction.count}',
                  style: style,
                ),
              ),
            ),
          ),
      ],
    );
  }
}
