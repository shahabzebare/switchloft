import 'package:material_ui/material_ui.dart';

import '../../../../core/text/text_direction.dart';
import '../../../../core/theme/emoji_font.dart';
import '../../../../core/theme/tokens.dart';

// What the bubble set shares (spec M3-11): the text style of message text
// and each text's own direction.

/// The text style of message bodies: Inter, with Noto Sans Arabic for
/// Arabic letters, and the flags font on Windows (P0-13 R4).
TextStyle bubbleTextStyle(BuildContext context) => TextStyle(
  fontFamily: SwitchloftFonts.ui,
  fontFamilyFallback: [SwitchloftFonts.arabic, ...emojiFontFallback()],
  fontSize: 14.5,
  height: 1.35,
  color: Theme.of(context).colorScheme.onSurface,
);

/// The style of a bubble's small print: its time, "Edited" and the like.
TextStyle bubbleMetaStyle(Color color) => TextStyle(
  fontFamily: SwitchloftFonts.ui,
  fontFamilyFallback: const [SwitchloftFonts.arabic],
  fontSize: 11,
  height: 1.2,
  color: color,
);

/// [text]'s own direction, from its first strong letter; [fallback] when it
/// has none (R10).
TextDirection ownDirection(String text, TextDirection fallback) =>
    switch (firstStrongDirection(text)) {
      StrongDirection.rtl => TextDirection.rtl,
      StrongDirection.ltr => TextDirection.ltr,
      null => fallback,
    };
