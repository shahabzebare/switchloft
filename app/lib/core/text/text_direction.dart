/// A bubble's text direction from its first strong character (spec P0-09, R7).
///
/// This follows UAX #9 rules P2 and P3, not `intl`'s word-count estimate.
/// Pure Dart, with no Flutter import (R1).
library;

import 'text_direction_table.g.dart';

/// The direction of a strong character.
enum StrongDirection {
  /// Bidi class L.
  ltr,

  /// Bidi class R or AL.
  rtl,
}

/// The direction of the first strong character in [text], or null if there is
/// none (UAX #9, rules P2 and P3).
///
/// Characters between an isolate initiator (U+2066 to U+2068) and its
/// matching PDI (U+2069) are skipped. An initiator with no matching PDI skips
/// to the end of its paragraph. When this returns null, the caller falls back
/// to the app's `Directionality`.
///
/// Strict P2 looks at one paragraph at a time. This reads the whole text,
/// because a bubble gets one direction: if the first paragraph has no strong
/// character, the next one decides, so `123\nمرحبا` is rtl.
StrongDirection? firstStrongDirection(String text) {
  var isolateDepth = 0;
  for (final rune in text.runes) {
    if (rune >= 0x2066 && rune <= 0x2068) {
      isolateDepth++;
    } else if (rune == 0x2069) {
      if (isolateDepth > 0) isolateDepth--;
    } else if (_isParagraphSeparator(rune)) {
      isolateDepth = 0;
    } else if (isolateDepth == 0) {
      final direction = strongDirectionOf(rune);
      if (direction != null) return direction;
    }
  }
  return null;
}

/// The direction of [codePoint] if its bidi class is L, R or AL, else null.
StrongDirection? strongDirectionOf(int codePoint) {
  const ranges = strongBidiRanges;
  var low = 0;
  var high = ranges.length ~/ 3 - 1;
  while (low <= high) {
    final middle = (low + high) >> 1;
    if (codePoint < ranges[middle * 3]) {
      high = middle - 1;
    } else if (codePoint > ranges[middle * 3 + 1]) {
      low = middle + 1;
    } else {
      return ranges[middle * 3 + 2] == 1
          ? StrongDirection.rtl
          : StrongDirection.ltr;
    }
  }
  return null;
}

/// Bidi class B: the characters that end a paragraph.
bool _isParagraphSeparator(int c) =>
    c == 0x0A ||
    c == 0x0D ||
    (c >= 0x1C && c <= 0x1E) ||
    c == 0x85 ||
    c == 0x2029;
