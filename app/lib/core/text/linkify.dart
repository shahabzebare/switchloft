/// Finds links and mentions in message text (spec P0-09, R5).
///
/// Pure Dart, with no Flutter import (R1).
library;

/// What a [LinkMatch] found.
enum LinkKind {
  /// An `http://`, `https://` or `www.` link.
  link,

  /// `@` followed by digits.
  mention,
}

/// A link or mention at `text[start, end)`.
final class LinkMatch {
  /// Creates a match.
  const LinkMatch(this.kind, this.start, this.end);

  /// Link or mention.
  final LinkKind kind;

  /// Index of the first code unit.
  final int start;

  /// Index just past the last code unit.
  final int end;

  @override
  bool operator ==(Object other) =>
      other is LinkMatch &&
      other.kind == kind &&
      other.start == start &&
      other.end == end;

  @override
  int get hashCode => Object.hash(kind, start, end);

  @override
  String toString() => 'LinkMatch($kind, $start, $end)';
}

/// Finds the links and mentions in `text[start, end)`, in order.
List<LinkMatch> findLinks(String text, [int start = 0, int? end]) => const [];

/// The URL to open for a link written as [linkText].
String linkUrl(String linkText) => linkText;
