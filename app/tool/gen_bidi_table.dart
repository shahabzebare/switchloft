// Generates lib/core/text/text_direction_table.g.dart from the Unicode
// Character Database file DerivedBidiClass.txt (spec P0-09, R8).
library;

/// A run of code points whose bidi class is strong: L, or R and AL.
final class StrongRange {
  /// Creates a range from [start] to [end], inclusive.
  const StrongRange(this.start, this.end, {required this.rtl});

  /// First code point.
  final int start;

  /// Last code point, inclusive.
  final int end;

  /// True for R and AL, false for L.
  final bool rtl;

  @override
  bool operator ==(Object other) =>
      other is StrongRange &&
      other.start == start &&
      other.end == end &&
      other.rtl == rtl;

  @override
  int get hashCode => Object.hash(start, end, rtl);

  @override
  String toString() =>
      'StrongRange(0x${start.toRadixString(16)}, 0x${end.toRadixString(16)}, '
      '${rtl ? 'rtl' : 'ltr'})';
}

/// The parsed file: its Unicode version and date, and the strong ranges.
final class BidiTable {
  /// Creates a table.
  const BidiTable(this.version, this.date, this.ranges);

  /// Unicode version, for example `18.0.0`.
  final String version;

  /// The file's `Date:` line.
  final String date;

  /// Strong ranges, sorted, with neighbours of the same direction merged.
  final List<StrongRange> ranges;
}

/// Parses DerivedBidiClass.txt.
BidiTable parseDerivedBidiClass(String source) => const BidiTable('', '', []);

/// Renders the Dart file for [table].
String renderTable(BidiTable table) => '';
