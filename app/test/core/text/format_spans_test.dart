import 'package:flutter/gestures.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/text/format_spans.dart';
import 'package:switchloft/core/text/whatsapp_format.dart';

// Spec P0-09: AC5 (R9).

const styles = FormatStyles(
  bold: TextStyle(fontWeight: FontWeight.w700),
  italic: TextStyle(fontStyle: FontStyle.italic),
  strike: TextStyle(decoration: TextDecoration.lineThrough),
  code: TextStyle(fontFamily: 'JetBrainsMono'),
  codeBlock: TextStyle(fontFamily: 'JetBrainsMono', fontSize: 13),
  quote: TextStyle(color: Color(0xFF667781)),
  link: TextStyle(
    color: Color(0xFF027EB5),
    decoration: TextDecoration.underline,
  ),
  mention: TextStyle(color: Color(0xFF1FA855)),
);

/// One sample of every node type, in the order the checks below expect.
const nodes = <FormatNode>[
  TextNode('plain '),
  BoldNode([TextNode('bold')]),
  ItalicNode([TextNode('italic')]),
  StrikeNode([TextNode('strike')]),
  InlineCodeNode('code'),
  CodeBlockNode('block\nlines'),
  QuoteNode([TextNode('quote')]),
  ListItemNode([TextNode('bullet')], ordered: false),
  ListItemNode([TextNode('third')], ordered: true, number: 3),
  LinkNode('https://www.example.com', 'www.example.com'),
  MentionNode('123456'),
];

TextSpan child(TextSpan root, int index) => root.children![index] as TextSpan;

/// The plain text of a span and its children.
String flat(InlineSpan span) => span.toPlainText(includeSemanticsLabels: false);

void main() {
  testWidgets('builds a styled span for every node type', (tester) async {
    final links = <String, TapGestureRecognizer>{};
    final mentions = <String, TapGestureRecognizer>{};
    addTearDown(() {
      for (final r in [...links.values, ...mentions.values]) {
        r.dispose();
      }
    });

    final root = buildFormattedSpan(
      nodes,
      styles,
      linkRecognizer: (url) => links[url] = TapGestureRecognizer(),
      mentionRecognizer: (number) => mentions[number] = TapGestureRecognizer(),
    );

    expect(root.children, hasLength(nodes.length));

    expect(child(root, 0).text, 'plain ');
    expect(child(root, 0).style, isNull);

    final styled = <int, (TextStyle, String)>{
      1: (styles.bold, 'bold'),
      2: (styles.italic, 'italic'),
      3: (styles.strike, 'strike'),
      4: (styles.code, 'code'),
      5: (styles.codeBlock, 'block\nlines'),
      6: (styles.quote, 'quote'),
      9: (styles.link, 'www.example.com'),
      // A left-to-right isolate (U+2066 … U+2069), see the bidi test below.
      10: (styles.mention, '\u2066@123456\u2069'),
    };
    for (final MapEntry(key: index, value: (style, text)) in styled.entries) {
      expect(child(root, index).style, style, reason: 'node $index');
      expect(flat(child(root, index)), text, reason: 'node $index');
    }

    expect(flat(child(root, 7)), '• bullet');
    expect(flat(child(root, 8)), '3. third');

    // Every recognizer is the one the caller's factory made, for the right
    // target. The builder makes none of its own.
    expect(links.keys, ['https://www.example.com']);
    expect(mentions.keys, ['123456']);
    expect(
      identical(child(root, 9).recognizer, links['https://www.example.com']),
      isTrue,
    );
    expect(identical(child(root, 10).recognizer, mentions['123456']), isTrue);
    var recognizers = 0;
    root.visitChildren((span) {
      if (span is TextSpan && span.recognizer != null) recognizers++;
      return true;
    });
    expect(recognizers, 2);

    // The tree renders.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: RichText(text: root),
      ),
    );
    expect(find.byType(RichText), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  testWidgets('nested styles nest as spans', (tester) async {
    final root = buildFormattedSpan(const [
      BoldNode([
        ItalicNode([TextNode('both')]),
      ]),
    ], styles);
    final bold = child(root, 0);
    expect(bold.style, styles.bold);
    final italic = child(bold, 0);
    expect(italic.style, styles.italic);
    expect(flat(italic), 'both');
  });

  testWidgets('a mention in right-to-left text keeps its @ before the '
      'digits (P0-13 R1)', (tester) async {
    final span = buildFormattedSpan(parseWhatsApp('مع @123456'), styles);
    final painter = TextPainter(
      text: TextSpan(style: const TextStyle(fontSize: 14), children: [span]),
      textDirection: TextDirection.rtl,
    )..layout();
    addTearDown(painter.dispose);
    final text = span.toPlainText(includeSemanticsLabels: false);
    Rect box(String char) {
      final i = text.indexOf(char);
      return painter
          .getBoxesForSelection(
            TextSelection(baseOffset: i, extentOffset: i + 1),
          )
          .single
          .toRect();
    }

    // Read left to right, the mention is "@123456": the @ sits on the left
    // of the digits, in a right-to-left paragraph too.
    expect(box('@').left, lessThan(box('1').left));
    expect(box('1').left, lessThan(box('6').left));
  });

  testWidgets('without factories, links and mentions get no recognizer', (
    tester,
  ) async {
    final root = buildFormattedSpan(const [
      LinkNode('https://example.com', 'https://example.com'),
      MentionNode('1'),
    ], styles);
    expect(child(root, 0).recognizer, isNull);
    expect(child(root, 1).recognizer, isNull);
    expect(flat(root), 'https://example.com\u2066@1\u2069');
  });
}
