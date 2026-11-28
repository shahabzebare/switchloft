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
///
/// - A link starts with `http://`, `https://` or `www.` (any case), at the
///   start of the text or after whitespace or punctuation. It runs to the next
///   whitespace, `<`, `>`, `"` or backtick, then drops a trailing `.`, `,`,
///   `!`, `?`, `:`, `;`, `،`, `؛`, `؟` or unbalanced `)`.
/// - A mention is `@` followed by digits, at the start of the text or after
///   whitespace.
///
/// Neighbours outside the range still count, so a range can start mid-text.
/// Runs in linear time.
List<LinkMatch> findLinks(String text, [int start = 0, int? end]) {
  final stop = end ?? text.length;
  final found = <LinkMatch>[];
  var i = start;
  while (i < stop) {
    final c = text.codeUnitAt(i);
    final match = c == _at
        ? _mentionAt(text, i, stop)
        : (c | 0x20) == 0x68 ||
              (c | 0x20) ==
                  0x77 // h, w in either case
        ? _linkAt(text, i, stop)
        : null;
    if (match != null) {
      found.add(match);
      i = match.end;
    } else {
      i++;
    }
  }
  return found;
}

/// The length of the `http://`, `https://` or `www.` prefix (any case) at
/// [at], or 0 if there is none before [stop].
int linkPrefixLength(String text, int at, [int? stop]) {
  final limit = stop ?? text.length;
  for (final prefix in const ['https://', 'http://', 'www.']) {
    if (at + prefix.length <= limit && _hasPrefix(text, at, prefix)) {
      return prefix.length;
    }
  }
  return 0;
}

/// Where a link from [start] to [end] really ends: without trailing
/// punctuation (`.`, `,`, `!`, `?`, `:`, `;`, `،`, `؛`, `؟`) or an unbalanced
/// `)`.
int trimLinkEnd(String text, int start, int end) {
  var opened = 0;
  var closed = 0;
  for (var k = start; k < end; k++) {
    final c = text.codeUnitAt(k);
    if (c == 0x28) opened++;
    if (c == 0x29) closed++;
  }
  var e = end;
  while (e > start) {
    final c = text.codeUnitAt(e - 1);
    if (_trailingPunctuation.contains(c)) {
      e--;
    } else if (c == 0x29 && closed > opened) {
      e--;
      closed--;
    } else {
      break;
    }
  }
  return e;
}

/// The URL to open for a link written as [linkText]: `www.` links get
/// `https://` in front.
String linkUrl(String linkText) =>
    linkPrefixLength(linkText, 0) == 4 ? 'https://$linkText' : linkText;

/// Whether the UTF-16 code unit [c] is whitespace, as `String.trim` sees it.
bool isWhitespaceUnit(int c) =>
    c == 0x20 ||
    (c >= 0x09 && c <= 0x0D) ||
    c == 0x85 ||
    c == 0xA0 ||
    c == 0x1680 ||
    (c >= 0x2000 && c <= 0x200A) ||
    c == 0x2028 ||
    c == 0x2029 ||
    c == 0x202F ||
    c == 0x205F ||
    c == 0x3000 ||
    c == 0xFEFF;

/// Whether the UTF-16 code unit [c] counts as punctuation next to formatting
/// markers and links: ASCII punctuation, the Arabic comma, semicolon and
/// question mark, `¡`, `¿`, `«`, `»`, and the dashes, quotes and ellipsis of
/// the General Punctuation block (U+2010 to U+2027).
bool isPunctuationUnit(int c) =>
    (c >= 0x21 && c <= 0x2F) ||
    (c >= 0x3A && c <= 0x40) ||
    (c >= 0x5B && c <= 0x60) ||
    (c >= 0x7B && c <= 0x7E) ||
    c == 0x060C || // ،
    c == 0x061B || // ؛
    c == 0x061F || // ؟
    c == 0xA1 ||
    c == 0xBF ||
    c == 0xAB ||
    c == 0xBB ||
    (c >= 0x2010 && c <= 0x2027);

const _at = 0x40;

const _trailingPunctuation = {
  0x2E, // .
  0x2C, // ,
  0x21, // !
  0x3F, // ?
  0x3A, // :
  0x3B, // ;
  0x060C, // ،
  0x061B, // ؛
  0x061F, // ؟
};

LinkMatch? _mentionAt(String text, int at, int stop) {
  if (at > 0 && !isWhitespaceUnit(text.codeUnitAt(at - 1))) return null;
  var j = at + 1;
  while (j < stop && _isDigit(text.codeUnitAt(j))) {
    j++;
  }
  return j > at + 1 ? LinkMatch(LinkKind.mention, at, j) : null;
}

LinkMatch? _linkAt(String text, int at, int stop) {
  if (at > 0) {
    final before = text.codeUnitAt(at - 1);
    if (!isWhitespaceUnit(before) && !isPunctuationUnit(before)) return null;
  }
  final prefix = linkPrefixLength(text, at, stop);
  if (prefix == 0) return null;
  var j = at + prefix;
  while (j < stop && _isUrlUnit(text.codeUnitAt(j))) {
    j++;
  }
  final end = trimLinkEnd(text, at, j);
  return end > at + prefix ? LinkMatch(LinkKind.link, at, end) : null;
}

bool _hasPrefix(String text, int at, String lowerCasePrefix) {
  for (var k = 0; k < lowerCasePrefix.length; k++) {
    final c = text.codeUnitAt(at + k);
    final folded = c >= 0x41 && c <= 0x5A ? c + 0x20 : c;
    if (folded != lowerCasePrefix.codeUnitAt(k)) return false;
  }
  return true;
}

bool _isUrlUnit(int c) =>
    c >= 0x21 &&
    !isWhitespaceUnit(c) &&
    c != 0x22 && // "
    c != 0x3C && // <
    c != 0x3E && // >
    c != 0x60; // `

bool _isDigit(int c) => c >= 0x30 && c <= 0x39;
