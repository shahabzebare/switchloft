import 'package:intl/intl.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';

/// Back to the newest message (spec M3-10, R6): a round button at the
/// bottom end of the thread, with how many new messages came while the
/// user read older ones.
class ScrollToBottomButton extends StatelessWidget {
  /// The button, with [count] new messages.
  const ScrollToBottomButton({
    super.key,
    required this.count,
    required this.onPressed,
  });

  /// How many new messages came.
  final int count;

  /// Goes to the newest message.
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final locale = Localizations.localeOf(context).toLanguageTag();
    return Semantics(
      value: count > 0 ? l10n.threadNewMessages(count) : null,
      child: Badge(
        isLabelVisible: count > 0,
        backgroundColor: colors.accent,
        textColor: colors.onAccent,
        label: ExcludeSemantics(
          child: Text(NumberFormat.compact(locale: locale).format(count)),
        ),
        child: IconButton.filledTonal(
          tooltip: l10n.threadScrollToBottom,
          onPressed: onPressed,
          style: IconButton.styleFrom(
            backgroundColor: colors.surface,
            foregroundColor: colors.ink2,
          ),
          icon: const Icon(Icons.keyboard_double_arrow_down),
        ),
      ),
    );
  }
}
