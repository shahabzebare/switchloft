/// WhatsApp message formatting: the node types and the parser (spec P0-09).
///
/// Pure Dart, with no Flutter import (R1). `format_spans.dart` turns the nodes
/// into a `TextSpan` tree.
library;

import 'linkify.dart';

/// One piece of a parsed message.
///
/// Nodes compare by value, so tests and caches can compare parse results.
sealed class FormatNode {
  /// Creates a node.
  const FormatNode();
}

/// Plain text, with no formatting.
final class TextNode extends FormatNode {
  /// Creates a text node.
  const TextNode(this.text);

  /// The text, exactly as written.
  final String text;

  @override
  bool operator ==(Object other) => other is TextNode && other.text == text;

  @override
  int get hashCode => text.hashCode;

  @override
  String toString() => 'TextNode(${_quoted(text)})';
}

/// A node that wraps other nodes, such as bold text.
sealed class ContainerNode extends FormatNode {
  /// Creates a container around [children].
  const ContainerNode(this.children);

  /// The nodes inside this one, in order.
  final List<FormatNode> children;

  @override
  bool operator ==(Object other) =>
      other.runtimeType == runtimeType &&
      other is ContainerNode &&
      _sameNodes(other.children, children);

  @override
  int get hashCode => Object.hash(runtimeType, Object.hashAll(children));

  @override
  String toString() => '$runtimeType(${children.join(', ')})';
}

/// `*bold*`.
final class BoldNode extends ContainerNode {
  /// Creates a bold node.
  const BoldNode(super.children);
}

/// `_italic_`.
final class ItalicNode extends ContainerNode {
  /// Creates an italic node.
  const ItalicNode(super.children);
}

/// `~strikethrough~`.
final class StrikeNode extends ContainerNode {
  /// Creates a strikethrough node.
  const StrikeNode(super.children);
}

/// A line starting with `> `.
final class QuoteNode extends ContainerNode {
  /// Creates a quote node.
  const QuoteNode(super.children);
}

/// A line starting with `- ` or `* ` (unordered) or `<number>. ` (ordered).
final class ListItemNode extends ContainerNode {
  /// Creates a list item. [number] is set for ordered items only.
  const ListItemNode(super.children, {required this.ordered, this.number});

  /// Whether the item is numbered.
  final bool ordered;

  /// The item's number, for ordered items. Null for unordered items.
  final int? number;

  @override
  bool operator ==(Object other) =>
      other is ListItemNode &&
      other.ordered == ordered &&
      other.number == number &&
      super == other;

  @override
  int get hashCode => Object.hash(super.hashCode, ordered, number);

  @override
  String toString() =>
      'ListItemNode(ordered: $ordered, number: $number, ${children.join(', ')})';
}

/// `` `inline code` ``. The text gets no formatting, links or mentions.
final class InlineCodeNode extends FormatNode {
  /// Creates an inline code node.
  const InlineCodeNode(this.text);

  /// The code, exactly as written between the backticks.
  final String text;

  @override
  bool operator ==(Object other) =>
      other is InlineCodeNode && other.text == text;

  @override
  int get hashCode => Object.hash(InlineCodeNode, text);

  @override
  String toString() => 'InlineCodeNode(${_quoted(text)})';
}

/// ```` ```code block``` ````, which may span lines. The text gets no
/// formatting, links or mentions.
final class CodeBlockNode extends FormatNode {
  /// Creates a code block node.
  const CodeBlockNode(this.text);

  /// The code, exactly as written between the triple backticks.
  final String text;

  @override
  bool operator ==(Object other) =>
      other is CodeBlockNode && other.text == text;

  @override
  int get hashCode => Object.hash(CodeBlockNode, text);

  @override
  String toString() => 'CodeBlockNode(${_quoted(text)})';
}

/// A link: `http://…`, `https://…` or `www.…`.
final class LinkNode extends FormatNode {
  /// Creates a link node.
  const LinkNode(this.url, this.text);

  /// The URL to open. `www.` links get an `https://` prefix.
  final String url;

  /// The link as written in the message.
  final String text;

  @override
  bool operator ==(Object other) =>
      other is LinkNode && other.url == url && other.text == text;

  @override
  int get hashCode => Object.hash(LinkNode, url, text);

  @override
  String toString() => 'LinkNode(${_quoted(url)}, ${_quoted(text)})';
}

/// A mention: `@` followed by digits.
final class MentionNode extends FormatNode {
  /// Creates a mention node.
  const MentionNode(this.number);

  /// The digits after the `@`.
  final String number;

  @override
  bool operator ==(Object other) =>
      other is MentionNode && other.number == number;

  @override
  int get hashCode => Object.hash(MentionNode, number);

  @override
  String toString() => 'MentionNode(${_quoted(number)})';
}

/// Parses WhatsApp-formatted [text] into nodes (spec P0-09, R2 to R6).
///
/// - ```` ```code blocks``` ```` are found first, anywhere in the text.
/// - Outside them, each line can be a quote (`> `), a bullet item (`- ` or
///   `* `) or a numbered item (`1. `, up to nine digits).
/// - Inside each line, `*bold*`, `_italic_`, `~strike~` and `` `code` ``
///   follow R3: a marker opens at the start or after whitespace or
///   punctuation, before a non-space; it closes after a non-space, before the
///   end, whitespace or punctuation. Inline formatting never crosses a line.
/// - Links and mentions are found before the markers, so a URL keeps its `_`,
///   `*` and `~`. A URL may end in markers that close formatting opened before
///   it, as in `*https://example.com*`.
///
/// Unmatched markers stay text. Never throws, and runs in linear time.
List<FormatNode> parseWhatsApp(String text) {
  final out = <FormatNode>[];
  var segmentStart = 0;
  var searchFrom = 0;
  while (true) {
    final open = text.indexOf('```', searchFrom);
    if (open < 0) break;
    final close = text.indexOf('```', open + 3);
    if (close < 0) break;
    if (close == open + 3) {
      // Nothing between: not a code block.
      searchFrom = close;
      continue;
    }
    _parseLines(text, segmentStart, open, out);
    out.add(CodeBlockNode(text.substring(open + 3, close)));
    segmentStart = searchFrom = close + 3;
  }
  _parseLines(text, segmentStart, text.length, out);
  return _merged(out);
}

const _newline = 0x0A;
const _space = 0x20;
const _star = 0x2A;
const _underscore = 0x5F;
const _tilde = 0x7E;
const _backtick = 0x60;

/// Parses `text[lo, hi)` line by line. Line breaks become text.
void _parseLines(String text, int lo, int hi, List<FormatNode> out) {
  var lineStart = lo;
  while (true) {
    var lineEnd = lineStart;
    while (lineEnd < hi && text.codeUnitAt(lineEnd) != _newline) {
      lineEnd++;
    }
    _parseLine(text, lineStart, lineEnd, out);
    if (lineEnd >= hi) return;
    out.add(const TextNode('\n'));
    lineStart = lineEnd + 1;
  }
}

void _parseLine(String text, int lo, int hi, List<FormatNode> out) {
  if (lo >= hi) return;
  // Quotes and list items only count at the real start of a line, not after a
  // code block on the same line.
  final atLineStart = lo == 0 || text.codeUnitAt(lo - 1) == _newline;
  if (atLineStart && hi - lo >= 2) {
    final first = text.codeUnitAt(lo);
    if (text.codeUnitAt(lo + 1) == _space) {
      if (first == 0x3E) {
        out.add(QuoteNode(_InlineScanner(text, lo + 2, hi).run()));
        return;
      }
      if (first == 0x2D || first == _star) {
        out.add(
          ListItemNode(_InlineScanner(text, lo + 2, hi).run(), ordered: false),
        );
        return;
      }
    }
    var digitsEnd = lo;
    while (digitsEnd < hi &&
        digitsEnd - lo < 10 &&
        _isDigit(text.codeUnitAt(digitsEnd))) {
      digitsEnd++;
    }
    final digits = digitsEnd - lo;
    if (digits > 0 &&
        digits <= 9 &&
        digitsEnd + 1 < hi &&
        text.codeUnitAt(digitsEnd) == 0x2E &&
        text.codeUnitAt(digitsEnd + 1) == _space) {
      out.add(
        ListItemNode(
          _InlineScanner(text, digitsEnd + 2, hi).run(),
          ordered: true,
          number: int.parse(text.substring(lo, digitsEnd)),
        ),
      );
      return;
    }
  }
  out.addAll(_InlineScanner(text, lo, hi).run());
}

/// An open `*`, `_` or `~` waiting for its closer.
final class _Frame {
  _Frame(this.marker, this.outIndex, this.position);

  /// The marker's code unit.
  final int marker;

  /// Index in the scanner's output of the marker's placeholder text node.
  final int outIndex;

  /// Index of the marker in the text.
  final int position;
}

/// One pass over one line with a delimiter stack.
///
/// The output is a flat list. An opening marker first goes in as a text node
/// (its placeholder); when it closes, everything after the placeholder is
/// wrapped in a style node. Openers that never close simply stay text. Each
/// node is moved at most once per wrap, so the pass is linear.
final class _InlineScanner {
  _InlineScanner(this.text, this.lo, this.hi);

  final String text;
  final int lo;
  final int hi;

  final _out = <FormatNode>[];
  final _frames = <_Frame>[];

  // Indexes into [_frames] of the open frames for each marker, innermost last.
  final _openStars = <int>[];
  final _openUnderscores = <int>[];
  final _openTildes = <int>[];

  /// Start of the text not yet added to [_out].
  late int _textStart = lo;

  List<int> _openFor(int marker) => switch (marker) {
    _star => _openStars,
    _underscore => _openUnderscores,
    _ => _openTildes,
  };

  List<FormatNode> run() {
    final links = findLinks(text, lo, hi);
    var nextLink = 0;
    final codeClosers = _codeClosers();
    var i = lo;
    while (i < hi) {
      if (nextLink < links.length && links[nextLink].start == i) {
        i = _addLink(links[nextLink]);
        nextLink++;
        continue;
      }
      final c = text.codeUnitAt(i);
      if (c == _backtick) {
        final close = codeClosers != null && _isCodeMarker(i) && _canOpen(i)
            ? (i + 2 <= hi ? codeClosers[i + 2 - lo] : -1)
            : -1;
        if (close >= 0) {
          _flush(i);
          _out.add(InlineCodeNode(text.substring(i + 1, close)));
          i = _textStart = close + 1;
          while (nextLink < links.length && links[nextLink].start < i) {
            nextLink++;
          }
          continue;
        }
      } else if (c == _star || c == _underscore || c == _tilde) {
        if (_canClose(i) && _close(c, i)) {
          i++;
          continue;
        }
        if (_canOpen(i)) {
          _open(c, i);
          i++;
          continue;
        }
      }
      i++;
    }
    _flush(hi);
    return _merged(_out);
  }

  void _flush(int upTo) {
    if (upTo > _textStart) _out.add(TextNode(text.substring(_textStart, upTo)));
    _textStart = upTo;
  }

  void _open(int marker, int i) {
    _flush(i);
    _frames.add(_Frame(marker, _out.length, i));
    _openFor(marker).add(_frames.length - 1);
    _out.add(TextNode(String.fromCharCode(marker)));
    _textStart = i + 1;
  }

  /// Closes the innermost open [marker] at [i]. False if there is none, or if
  /// nothing would be inside.
  bool _close(int marker, int i) {
    final open = _openFor(marker);
    if (open.isEmpty) return false;
    final index = open.last;
    final frame = _frames[index];
    if (i == frame.position + 1) return false;
    _flush(i);
    // Markers opened inside this one and still open stay text.
    for (var f = _frames.length - 1; f > index; f--) {
      _openFor(_frames[f].marker).removeLast();
    }
    _frames.length = index;
    open.removeLast();
    final children = _merged(_out.sublist(frame.outIndex + 1));
    _out
      ..length = frame.outIndex
      ..add(switch (marker) {
        _star => BoldNode(children),
        _underscore => ItalicNode(children),
        _ => StrikeNode(children),
      });
    _textStart = i + 1;
    return true;
  }

  /// Adds a link or mention and returns where scanning continues.
  int _addLink(LinkMatch match) {
    var end = match.end;
    if (match.kind == LinkKind.link) end = _giveBackClosers(match.start, end);
    _flush(match.start);
    final written = text.substring(match.start, end);
    _out.add(
      match.kind == LinkKind.link
          ? LinkNode(linkUrl(written), written)
          : MentionNode(written.substring(1)),
    );
    _textStart = end;
    return end;
  }

  /// A link can end in markers that close formatting opened before it, as in
  /// `*https://example.com*`. Returns the link's end without them, so they
  /// close. Keeps the link whole if no opener is waiting for them.
  int _giveBackClosers(int start, int end) {
    var stars = _openStars.length;
    var underscores = _openUnderscores.length;
    var tildes = _openTildes.length;
    var e = end;
    while (e > start + 1 && _canClose(e - 1)) {
      final c = text.codeUnitAt(e - 1);
      if (c == _star && stars > 0) {
        stars--;
      } else if (c == _underscore && underscores > 0) {
        underscores--;
      } else if (c == _tilde && tildes > 0) {
        tildes--;
      } else {
        break;
      }
      e--;
    }
    if (e == end) return end;
    final trimmed = trimLinkEnd(text, start, e);
    // Still a link after the prefix? Otherwise keep it whole.
    return trimmed > start + linkPrefixLength(text, start, hi) ? trimmed : end;
  }

  /// For each index from [lo] to [hi], the first backtick at or after it that
  /// can close inline code, or -1. Null if the line has no backtick.
  List<int>? _codeClosers() {
    var any = false;
    for (var k = lo; k < hi && !any; k++) {
      any = text.codeUnitAt(k) == _backtick;
    }
    if (!any) return null;
    final next = List<int>.filled(hi - lo + 1, -1);
    for (var k = hi - 1; k >= lo; k--) {
      final closes =
          text.codeUnitAt(k) == _backtick && _isCodeMarker(k) && _canClose(k);
      next[k - lo] = closes ? k : next[k + 1 - lo];
    }
    return next;
  }

  /// A single backtick. Runs of two or more are text (three make code blocks).
  bool _isCodeMarker(int i) =>
      (i == 0 || text.codeUnitAt(i - 1) != _backtick) &&
      (i + 1 >= text.length || text.codeUnitAt(i + 1) != _backtick);

  /// R3: at the start or after whitespace or punctuation, before a non-space.
  bool _canOpen(int i) {
    if (i + 1 >= hi || isWhitespaceUnit(text.codeUnitAt(i + 1))) return false;
    if (i == 0) return true;
    final before = text.codeUnitAt(i - 1);
    return isWhitespaceUnit(before) || isPunctuationUnit(before);
  }

  /// R3: after a non-space, before the end, whitespace or punctuation.
  bool _canClose(int i) {
    if (i <= lo || isWhitespaceUnit(text.codeUnitAt(i - 1))) return false;
    if (i + 1 >= hi) return true;
    final after = text.codeUnitAt(i + 1);
    return isWhitespaceUnit(after) || isPunctuationUnit(after);
  }
}

/// Joins neighbouring text nodes and drops empty ones.
List<FormatNode> _merged(List<FormatNode> nodes) {
  final result = <FormatNode>[];
  final run = StringBuffer();
  void endRun() {
    if (run.isEmpty) return;
    result.add(TextNode(run.toString()));
    run.clear();
  }

  for (final node in nodes) {
    if (node is TextNode) {
      run.write(node.text);
    } else {
      endRun();
      result.add(node);
    }
  }
  endRun();
  return result;
}

bool _isDigit(int c) => c >= 0x30 && c <= 0x39;

bool _sameNodes(List<FormatNode> a, List<FormatNode> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

String _quoted(String s) => "'${s.replaceAll('\n', r'\n')}'";
