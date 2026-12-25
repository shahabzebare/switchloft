import 'package:material_ui/material_ui.dart';

import '../../../core/text/text_direction.dart';

/// One line of a chat's own text, such as its name, in the direction of its
/// first strong character (plan §5.5): an English name keeps its order in
/// an Arabic window, and a phone number keeps its order. A text without a
/// strong character, such as a number, reads left to right. Either way it
/// sits at the start of the window's direction, ellipsized at its own end.
///
/// Not for a preview line, which the app composes with a prefix: that one
/// is in the UI's direction, with its parts as isolates (`chatPreview`).
class OwnDirectionText extends StatelessWidget {
  /// [text] in [style].
  const OwnDirectionText(this.text, {super.key, this.style});

  /// The text.
  final String text;

  /// Its style.
  final TextStyle? style;

  @override
  Widget build(BuildContext context) {
    final window = Directionality.of(context);
    final own = switch (firstStrongDirection(text)) {
      StrongDirection.rtl => TextDirection.rtl,
      StrongDirection.ltr || null => TextDirection.ltr,
    };
    return Text(
      text,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      textDirection: own,
      // At the start of the window's direction, whichever its own is.
      textAlign: own == window ? TextAlign.start : TextAlign.end,
      style: style,
    );
  }
}
