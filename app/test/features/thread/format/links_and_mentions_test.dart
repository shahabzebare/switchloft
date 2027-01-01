// Spec M3-11, AC2 (R2, R3): links and mentions in left-to-right and
// right-to-left text. Only http and https links, written out or as a bare
// domain, become links: `javascript:`, `file:` and every other scheme stay
// text. A mention shows the name of the person it mentions, and only when
// the message mentions them.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/text/format_spans.dart';
import 'package:switchloft/core/text/whatsapp_format.dart';
import 'package:switchloft/features/thread/format/mentions.dart';

/// Every link in [nodes], however deep.
List<LinkNode> linksIn(List<FormatNode> nodes) => [
  for (final node in nodes)
    ...switch (node) {
      LinkNode() => [node],
      ContainerNode(:final children) => linksIn(children),
      _ => const <LinkNode>[],
    },
];

LinkNode link(String url, String text) => LinkNode(url, text);

const _mention = TextStyle(color: Color(0xFF006B58));

const _styles = FormatStyles(
  bold: TextStyle(fontWeight: FontWeight.w700),
  italic: TextStyle(fontStyle: FontStyle.italic),
  strike: TextStyle(decoration: TextDecoration.lineThrough),
  code: TextStyle(fontFamily: 'JetBrainsMono'),
  codeBlock: TextStyle(fontFamily: 'JetBrainsMono'),
  quote: TextStyle(),
  link: TextStyle(color: Color(0xFF0275A8)),
  mention: _mention,
);

/// The leaf spans of [span], in order.
List<TextSpan> leaves(InlineSpan span) => [
  if (span is TextSpan) ...[
    if (span.text != null) span,
    for (final child in span.children ?? const <InlineSpan>[]) ...leaves(child),
  ],
];

const _fsi = '\u2068';
const _lri = '\u2066';
const _pdi = '\u2069';

void main() {
  group('bare domains become https links (R2)', () {
    final cases = <(String, String, List<LinkNode>)>[
      (
        'in a sentence',
        'see example.com now',
        [link('https://example.com', 'example.com')],
      ),
      (
        'with a path, query and fragment, less the full stop',
        'Docs: docs.flutter.dev/ui/layout?x=1#top.',
        [
          link(
            'https://docs.flutter.dev/ui/layout?x=1#top',
            'docs.flutter.dev/ui/layout?x=1#top',
          ),
        ],
      ),
      (
        'a country domain',
        'bit.ly/abc',
        [link('https://bit.ly/abc', 'bit.ly/abc')],
      ),
      (
        'in capitals',
        'EXAMPLE.COM',
        [link('https://EXAMPLE.COM', 'EXAMPLE.COM')],
      ),
      (
        'in bold',
        '*example.org*',
        [link('https://example.org', 'example.org')],
      ),
      (
        'in brackets',
        '(example.com)',
        [link('https://example.com', 'example.com')],
      ),
      (
        'in Arabic text',
        'زوروا example.com اليوم',
        [link('https://example.com', 'example.com')],
      ),
      (
        'before an Arabic comma',
        'الموقع shop.example.sa، شكراً',
        [link('https://shop.example.sa', 'shop.example.sa')],
      ),
      (
        'with a port',
        'example.com:8080/x',
        [link('https://example.com:8080/x', 'example.com:8080/x')],
      ),
      (
        'in italics',
        '_example.com_',
        [link('https://example.com', 'example.com')],
      ),
    ];
    for (final (name, input, expected) in cases) {
      test(name, () => expect(linksIn(parseWhatsApp(input)), expected));
    }
  });

  group('text that only looks like a domain stays text (R2)', () {
    for (final input in [
      'report.pdf',
      'photo.jpg and notes.txt',
      'v1.2.3',
      'at 10.30 today',
      'e.g. this, i.e. that',
      'hello.world',
      'example.community',
      'write to sara@example.com',
      'a-.com',
      'foo_example.com',
      'الملف report.pdf جاهز',
    ]) {
      test('"$input"', () => expect(linksIn(parseWhatsApp(input)), isEmpty));
    }
  });

  group('javascript:, file: and other schemes never become links (R2)', () {
    for (final input in [
      'javascript:alert(1)',
      'JavaScript:alert(document.cookie)',
      'javascript://example.com/%0Aalert(1)',
      'file:///etc/passwd',
      'file://server.example.com/share',
      'ftp://example.com/file',
      'mailto:someone@example.com',
      'data:text/html,<b>hi</b>',
      'افتح javascript:alert(1) الآن',
      'الملف file:///C:/secret.txt',
    ]) {
      test('"$input"', () => expect(linksIn(parseWhatsApp(input)), isEmpty));
    }
  });

  group('http and https links in both directions (R2)', () {
    test('left to right', () {
      expect(linksIn(parseWhatsApp('open https://example.com/a now')), [
        link('https://example.com/a', 'https://example.com/a'),
      ]);
    });
    test('right to left, before an Arabic question mark', () {
      expect(linksIn(parseWhatsApp('هل رأيت http://example.com؟')), [
        link('http://example.com', 'http://example.com'),
      ]);
    });
  });

  group('mentions match the people the message mentions (R3)', () {
    final namer = mentionNamer(const [
      PersonDto(id: '15550001111@c.us', displayName: 'Sara'),
      PersonDto(id: '123456789012345@lid', displayName: 'Omar'),
      PersonDto(id: '120363000000000001@g.us', displayName: 'Team'),
      PersonDto(id: 'status@broadcast', displayName: 'Status'),
    ]);

    test('by the number of a @c.us id', () {
      expect(namer('15550001111'), 'Sara');
    });
    test('by the number of a @lid id', () {
      expect(namer('123456789012345'), 'Omar');
    });
    test('a number the message doesn\'t mention names no one', () {
      expect(namer('15550002222'), isNull);
    });
    test('a group or a broadcast is never a mention', () {
      expect(namer('120363000000000001'), isNull);
      expect(namer('status'), isNull);
    });
    test('no mentions name no one', () {
      expect(mentionNamer(const [])('15550001111'), isNull);
    });

    InlineSpan spanOf(String text) =>
        buildFormattedSpan(parseWhatsApp(text), _styles, mentionName: namer);

    test('left to right: "@name" in the mention color, an unknown number '
        'as plain text', () {
      final spans = leaves(spanOf('hi @15550001111 and @15550002222'));
      final sara = spans.singleWhere((s) => s.text!.contains('Sara'));
      expect(sara.text, '$_fsi@Sara$_pdi');
      expect(sara.style, _mention);
      final other = spans.singleWhere((s) => s.text!.contains('2222'));
      expect(other.text, '$_lri@15550002222$_pdi');
      expect(other.style, isNull);
    });

    test('right to left: an Arabic name keeps its own direction', () {
      final namer = mentionNamer(const [
        PersonDto(id: '15550001111@c.us', displayName: 'سارة'),
      ]);
      final span = buildFormattedSpan(
        parseWhatsApp('شكراً @15550001111'),
        _styles,
        mentionName: namer,
      );
      final mention = leaves(span).singleWhere((s) => s.style == _mention);
      expect(mention.text, '$_fsi@سارة$_pdi');
      expect(span.toPlainText(), 'شكراً $_fsi@سارة$_pdi');
    });

    test('without a namer every mention keeps its number and color, as '
        'P0-09 built it', () {
      final span = buildFormattedSpan(parseWhatsApp('@15550001111'), _styles);
      final mention = leaves(span).single;
      expect(mention.text, '$_lri@15550001111$_pdi');
      expect(mention.style, _mention);
    });
  });
}
