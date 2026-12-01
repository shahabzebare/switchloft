/// Builds a `TextSpan` tree from parsed WhatsApp nodes (spec P0-09, R9).
///
/// The only file in `core/text/` that imports Flutter (R1).
library;

import 'package:flutter/gestures.dart';
import 'package:flutter/painting.dart';

import 'whatsapp_format.dart';

/// The style for each kind of formatted text.
///
/// Each style is merged over the style the span inherits, so set only what the
/// format changes: for example `fontWeight` for bold.
final class FormatStyles {
  /// Creates the styles.
  const FormatStyles({
    required this.bold,
    required this.italic,
    required this.strike,
    required this.code,
    required this.codeBlock,
    required this.quote,
    required this.link,
    required this.mention,
  });

  /// `*bold*`.
  final TextStyle bold;

  /// `_italic_`.
  final TextStyle italic;

  /// `~strikethrough~`.
  final TextStyle strike;

  /// `` `inline code` ``.
  final TextStyle code;

  /// ```` ```code block``` ````.
  final TextStyle codeBlock;

  /// `> quote` lines.
  final TextStyle quote;

  /// Links.
  final TextStyle link;

  /// `@` mentions.
  final TextStyle mention;
}

/// Makes the recognizer for a link to [url]. The caller owns and disposes it.
typedef LinkRecognizerFactory = GestureRecognizer Function(String url);

/// Makes the recognizer for a mention of [number]. The caller owns and
/// disposes it.
typedef MentionRecognizerFactory = GestureRecognizer Function(String number);

/// Builds the span tree for [nodes].
///
/// The root span has no style, so it takes the bubble's. Styled nodes nest, so
/// `*_both_*` is a bold span around an italic one. Bullet items start with
/// `• ` and numbered items with `<number>. `.
///
/// Links and mentions get their recognizers from [linkRecognizer] and
/// [mentionRecognizer]; this function never creates one. Without a factory
/// they get none. The caller owns the recognizers and disposes them.
TextSpan buildFormattedSpan(
  List<FormatNode> nodes,
  FormatStyles styles, {
  LinkRecognizerFactory? linkRecognizer,
  MentionRecognizerFactory? mentionRecognizer,
}) => _SpanBuilder(
  styles,
  linkRecognizer,
  mentionRecognizer,
).spanFor(nodes, null);

final class _SpanBuilder {
  _SpanBuilder(this.styles, this.linkRecognizer, this.mentionRecognizer);

  final FormatStyles styles;
  final LinkRecognizerFactory? linkRecognizer;
  final MentionRecognizerFactory? mentionRecognizer;

  TextSpan spanFor(
    List<FormatNode> children,
    TextStyle? style, [
    String? lead,
  ]) => TextSpan(
    text: lead,
    style: style,
    children: [for (final child in children) _span(child)],
  );

  static const _lri = '\u2066'; // LEFT-TO-RIGHT ISOLATE
  static const _pdi = '\u2069'; // POP DIRECTIONAL ISOLATE

  InlineSpan _span(FormatNode node) => switch (node) {
    TextNode(:final text) => TextSpan(text: text),
    BoldNode(:final children) => spanFor(children, styles.bold),
    ItalicNode(:final children) => spanFor(children, styles.italic),
    StrikeNode(:final children) => spanFor(children, styles.strike),
    QuoteNode(:final children) => spanFor(children, styles.quote),
    ListItemNode(:final children, :final ordered, :final number) => spanFor(
      children,
      null,
      ordered ? '$number. ' : '• ',
    ),
    InlineCodeNode(:final text) => TextSpan(text: text, style: styles.code),
    CodeBlockNode(:final text) => TextSpan(text: text, style: styles.codeBlock),
    LinkNode(:final url, :final text) => TextSpan(
      text: text,
      style: styles.link,
      recognizer: linkRecognizer?.call(url),
    ),
    // A left-to-right isolate, so "@number" reads the same in a
    // right-to-left paragraph: otherwise the neutral @ takes the
    // paragraph's direction and lands after the digits (P0-13).
    MentionNode(:final number) => TextSpan(
      text: '$_lri@$number$_pdi',
      style: styles.mention,
      recognizer: mentionRecognizer?.call(number),
    ),
  };
}
