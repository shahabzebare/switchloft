/// Finds links and mentions in message text (spec P0-09, R5).
///
/// Pure Dart, with no Flutter import (R1).
library;

/// What a [LinkMatch] found.
enum LinkKind {
  /// An `http://`, `https://` or `www.` link, or a bare domain.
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
/// - A bare domain is a link too (spec M3-11, R2): ASCII labels joined by
///   dots, whose last label is a common top-level domain or a country's
///   ([isLinkTld]), with a letter in a label before it, at the start of
///   the text or after whitespace or
///   punctuation other than what joins a URL (`/`, `:`, `@`, `.`, `-` and
///   the like, and `_` inside a word), so a domain inside another scheme's
///   URL, an email address or an identifier stays text. A port and a path may follow, as in a link.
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
        ? _linkAt(text, i, stop) ?? _bareDomainAt(text, i, stop)
        : _isLabelUnit(c)
        ? _bareDomainAt(text, i, stop)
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

/// The URL to open for a link written as [linkText]: `www.` links and bare
/// domains get `https://` in front.
String linkUrl(String linkText) => switch (linkPrefixLength(linkText, 0)) {
  0 || 4 => 'https://$linkText',
  _ => linkText,
};

/// Whether [label] (any case) ends a bare domain: a common generic
/// top-level domain, or a country's.
bool isLinkTld(String label) => _tlds.contains(label.toLowerCase());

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

/// A bare domain at [at], with its port and path: the link it is, or null.
LinkMatch? _bareDomainAt(String text, int at, int stop) {
  if (at > 0) {
    final before = text.codeUnitAt(at - 1);
    final opens =
        isWhitespaceUnit(before) ||
        (isPunctuationUnit(before) && !_joiners.contains(before));
    if (!opens) return null;
    // An underscore inside a word joins the domain to it, as in
    // "foo_example.com"; one that opens italics doesn't.
    if (before == _underscore && at > 1) {
      final word = text.codeUnitAt(at - 2);
      if (!isWhitespaceUnit(word) && !isPunctuationUnit(word)) return null;
    }
  }
  // The labels: letters, digits and inner hyphens, joined by single dots.
  var j = at;
  var labels = 0;
  var lastStart = at;
  // Whether a label before the last has a letter: "1.no" is a numbered
  // line, not Norway.
  var lettered = false;
  while (true) {
    final start = j;
    while (j < stop && _isLabelUnit(text.codeUnitAt(j))) {
      j++;
    }
    if (j == start ||
        text.codeUnitAt(start) == _hyphen ||
        text.codeUnitAt(j - 1) == _hyphen) {
      return null;
    }
    if (labels > 0 && !lettered) {
      lettered = _hasLetter(text, lastStart, start - 1);
    }
    labels++;
    lastStart = start;
    final more =
        j + 1 < stop &&
        text.codeUnitAt(j) == _dot &&
        _isLabelUnit(text.codeUnitAt(j + 1));
    if (!more) break;
    j++;
  }
  if (labels < 2 || !lettered || !isLinkTld(text.substring(lastStart, j))) {
    return null;
  }
  if (j < stop && text.codeUnitAt(j) == _at) return null; // an email's name
  // A port, then a path, query or fragment.
  if (j + 1 < stop &&
      text.codeUnitAt(j) == _colon &&
      _isDigit(text.codeUnitAt(j + 1))) {
    j++;
    while (j < stop && _isDigit(text.codeUnitAt(j))) {
      j++;
    }
  }
  final domainEnd = j;
  if (j < stop && _pathStarts.contains(text.codeUnitAt(j))) {
    while (j < stop && _isUrlUnit(text.codeUnitAt(j))) {
      j++;
    }
  }
  final end = trimLinkEnd(text, at, j);
  return LinkMatch(LinkKind.link, at, end < domainEnd ? domainEnd : end);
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

/// Whether `text[start, end)` has an ASCII letter.
bool _hasLetter(String text, int start, int end) {
  for (var k = start; k < end; k++) {
    final c = text.codeUnitAt(k) | 0x20;
    if (c >= 0x61 && c <= 0x7A) return true;
  }
  return false;
}

/// An ASCII letter, digit or hyphen: what a domain's labels are made of.
bool _isLabelUnit(int c) =>
    _isDigit(c) ||
    (c >= 0x41 && c <= 0x5A) ||
    (c >= 0x61 && c <= 0x7A) ||
    c == _hyphen;

const _hyphen = 0x2D;
const _underscore = 0x5F;
const _dot = 0x2E;
const _colon = 0x3A;

/// What starts a bare domain's path: `/`, `?` or `#`.
const _pathStarts = {0x2F, 0x3F, 0x23};

/// Punctuation that joins a domain to what comes before it in a URL or an
/// address, so no bare domain starts after it: `/`, `\`, `:`, `@`, `.`,
/// `-`, `=`, `&`, `%`, `+`, `#`, `?` and `$`.
const _joiners = {
  0x2F,
  0x5C,
  0x3A,
  0x40,
  0x2E,
  0x2D,
  0x3D,
  0x26,
  0x25,
  0x2B,
  0x23,
  0x3F,
  0x24,
};

/// The top-level domains a bare domain can end in: common generic ones,
/// and every country's.
const _tlds = {
  // Generic.
  'com', 'org', 'net', 'edu', 'gov', 'mil', 'int', 'info', 'biz', 'name',
  'pro', 'mobi', 'asia', 'app', 'dev', 'xyz', 'online', 'site', 'shop',
  'store', 'tech', 'blog', 'news', 'cloud', 'page', 'link', 'live',
  // Countries.
  'ac', 'ad', 'ae', 'af', 'ag', 'ai', 'al', 'am', 'ao', 'aq', 'ar', 'as',
  'at', 'au', 'aw', 'ax', 'az', 'ba', 'bb', 'bd', 'be', 'bf', 'bg', 'bh',
  'bi', 'bj', 'bm', 'bn', 'bo', 'br', 'bs', 'bt', 'bw', 'by', 'bz', 'ca',
  'cc', 'cd', 'cf', 'cg', 'ch', 'ci', 'ck', 'cl', 'cm', 'cn', 'co', 'cr',
  'cu', 'cv', 'cw', 'cx', 'cy', 'cz', 'de', 'dj', 'dk', 'dm', 'do', 'dz',
  'ec', 'ee', 'eg', 'er', 'es', 'et', 'eu', 'fi', 'fj', 'fk', 'fm', 'fo',
  'fr', 'ga', 'gd', 'ge', 'gf', 'gg', 'gh', 'gi', 'gl', 'gm', 'gn', 'gp',
  'gq', 'gr', 'gs', 'gt', 'gu', 'gw', 'gy', 'hk', 'hm', 'hn', 'hr', 'ht',
  'hu', 'id', 'ie', 'il', 'im', 'in', 'io', 'iq', 'ir', 'is', 'it', 'je',
  'jm', 'jo', 'jp', 'ke', 'kg', 'kh', 'ki', 'km', 'kn', 'kp', 'kr', 'kw',
  'ky', 'kz', 'la', 'lb', 'lc', 'li', 'lk', 'lr', 'ls', 'lt', 'lu', 'lv',
  'ly', 'ma', 'mc', 'md', 'me', 'mg', 'mh', 'mk', 'ml', 'mm', 'mn', 'mo',
  'mp', 'mq', 'mr', 'ms', 'mt', 'mu', 'mv', 'mw', 'mx', 'my', 'mz', 'na',
  'nc', 'ne', 'nf', 'ng', 'ni', 'nl', 'no', 'np', 'nr', 'nu', 'nz', 'om',
  'pa', 'pe', 'pf', 'pg', 'ph', 'pk', 'pl', 'pm', 'pn', 'pr', 'ps', 'pt',
  'pw', 'py', 'qa', 're', 'ro', 'rs', 'ru', 'rw', 'sa', 'sb', 'sc', 'sd',
  'se', 'sg', 'sh', 'si', 'sk', 'sl', 'sm', 'sn', 'so', 'sr', 'ss', 'st',
  'su', 'sv', 'sx', 'sy', 'sz', 'tc', 'td', 'tf', 'tg', 'th', 'tj', 'tk',
  'tl', 'tm', 'tn', 'to', 'tr', 'tt', 'tv', 'tw', 'tz', 'ua', 'ug', 'uk',
  'us', 'uy', 'uz', 'va', 'vc', 've', 'vg', 'vi', 'vn', 'vu', 'wf', 'ws',
  'ye', 'yt', 'za', 'zm', 'zw',
};
