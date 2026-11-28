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
TextSpan buildFormattedSpan(
  List<FormatNode> nodes,
  FormatStyles styles, {
  LinkRecognizerFactory? linkRecognizer,
  MentionRecognizerFactory? mentionRecognizer,
}) => const TextSpan();
