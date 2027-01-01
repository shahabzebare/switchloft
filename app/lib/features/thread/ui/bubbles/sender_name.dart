import 'package:material_ui/material_ui.dart';

import '../../../../core/theme/tokens.dart';
import 'bubble_style.dart';

/// The color of the name of the sender [id] on a received bubble in a
/// group (spec M3-11, R9): one of the palette's, picked by a hash of the
/// id, so a person keeps their color in every group and the same place in
/// both themes' palettes.
Color senderNameColor(String id, Brightness brightness) {
  final palette = SwitchloftBubbleColors.senders(brightness);
  return palette[_fnv1a(id) % palette.length];
}

/// FNV-1a over the UTF-16 code units, 32 bits: the same on every run and
/// platform, which `String.hashCode` doesn't promise.
int _fnv1a(String text) {
  var hash = 0x811C9DC5;
  for (final unit in text.codeUnits) {
    hash = ((hash ^ unit) * 0x01000193) & 0xFFFFFFFF;
  }
  return hash;
}

/// Who sent a received message, in [color] and in the direction of the
/// name's first strong letter: a number reads left to right, even in an RTL
/// app.
class SenderName extends StatelessWidget {
  /// The name [name], in [color].
  const SenderName({super.key, required this.name, required this.color});

  /// The sender's name, as the core gives it.
  final String name;

  /// [senderNameColor] of the sender.
  final Color color;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsetsDirectional.only(bottom: 2),
    child: Text(
      name,
      textDirection: ownDirection(name, TextDirection.ltr),
      style: TextStyle(
        fontFamily: SwitchloftFonts.ui,
        fontFamilyFallback: const [SwitchloftFonts.arabic],
        fontSize: 12.5,
        fontWeight: FontWeight.w600,
        color: color,
      ),
    ),
  );
}
