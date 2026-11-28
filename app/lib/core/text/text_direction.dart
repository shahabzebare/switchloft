/// A bubble's text direction from its first strong character (spec P0-09, R7).
///
/// Pure Dart, with no Flutter import (R1).
library;

/// The direction of a strong character.
enum StrongDirection {
  /// Bidi class L.
  ltr,

  /// Bidi class R or AL.
  rtl,
}

/// The direction of the first strong character in [text], or null if there is
/// none (UAX #9, rules P2 and P3).
StrongDirection? firstStrongDirection(String text) => null;

/// The direction of [codePoint] if its bidi class is L, R or AL, else null.
StrongDirection? strongDirectionOf(int codePoint) => null;
