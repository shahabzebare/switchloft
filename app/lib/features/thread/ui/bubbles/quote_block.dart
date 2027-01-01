import 'package:material_ui/material_ui.dart';

import '../../../../core/bridge/core_api.dart';
import '../../../../core/l10n/l10n.dart';
import '../../../../core/theme/tokens.dart';
import '../../../../core/widgets/message_kind.dart';
import 'bubble_style.dart';

/// The message a message answers, above its text (spec M3-11, R4): who sent
/// it, an icon for its kind, and one line of it, or the kind's name for
/// media without text. A quote of a stored message is a button that jumps
/// to it.
class QuoteBlock extends StatelessWidget {
  /// The quote of [quoted], in [ink]; tapping it calls [onTap] with the
  /// quoted message when that is stored.
  const QuoteBlock({
    super.key,
    required this.quoted,
    required this.ink,
    this.onTap,
  });

  /// What the core says of the quoted message.
  final QuotedDto quoted;

  /// The colors of the quoting bubble.
  final BubbleInk ink;

  /// Jumps to the quoted message.
  final ValueChanged<MsgRef>? onTap;

  @override
  Widget build(BuildContext context) {
    final body = quoted.body?.trim() ?? '';
    final icon = messageKindIcon(quoted.kind);
    final text = body.isNotEmpty || quoted.kind == MessageKindDto.text
        ? body
        : messageKindName(quoted.kind, context.l10n);
    final sender = quoted.senderName;
    final box = Container(
      margin: const EdgeInsetsDirectional.only(bottom: 4),
      padding: const EdgeInsetsDirectional.fromSTEB(8, 4, 8, 4),
      decoration: BoxDecoration(
        color: ink.quote,
        border: BorderDirectional(
          start: BorderSide(color: ink.mention, width: 3),
        ),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (sender != null)
            Text(
              sender,
              textDirection: ownDirection(sender, TextDirection.ltr),
              style: TextStyle(
                fontFamily: SwitchloftFonts.ui,
                fontFamilyFallback: const [SwitchloftFonts.arabic],
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
                color: ink.mention,
              ),
            ),
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              if (icon != null) ...[
                Icon(icon, size: 14, color: ink.meta),
                const SizedBox(width: 4),
              ],
              Flexible(
                child: Text(
                  text,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  textDirection: ownDirection(text, Directionality.of(context)),
                  style: bubbleTextStyle(context)
                      .copyWith(fontSize: 13, color: ink.meta),
                ),
              ),
            ],
          ),
        ],
      ),
    );
    final msg = quoted.msg;
    final tap = onTap;
    if (msg == null || tap == null) return box;
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => tap(msg),
        child: box,
      ),
    );
  }
}
