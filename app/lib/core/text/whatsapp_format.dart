/// WhatsApp message formatting: the node types and the parser (spec P0-09).
///
/// Pure Dart, with no Flutter import (R1). `format_spans.dart` turns the nodes
/// into a `TextSpan` tree.
library;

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
List<FormatNode> parseWhatsApp(String text) =>
    text.isEmpty ? const [] : [TextNode(text)];

bool _sameNodes(List<FormatNode> a, List<FormatNode> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

String _quoted(String s) => "'${s.replaceAll('\n', r'\n')}'";
