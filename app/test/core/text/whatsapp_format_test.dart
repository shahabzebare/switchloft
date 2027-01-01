import 'dart:math';

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/text/whatsapp_format.dart';

// Spec P0-09: AC1 (R2, R3, R4), AC2 (R5) and AC3 (R6).

TextNode t(String text) => TextNode(text);
BoldNode b(List<FormatNode> children) => BoldNode(children);
ItalicNode i(List<FormatNode> children) => ItalicNode(children);
StrikeNode s(List<FormatNode> children) => StrikeNode(children);
QuoteNode q(List<FormatNode> children) => QuoteNode(children);
InlineCodeNode code(String text) => InlineCodeNode(text);
CodeBlockNode block(String text) => CodeBlockNode(text);
ListItemNode bullet(List<FormatNode> children) =>
    ListItemNode(children, ordered: false);
ListItemNode numbered(int number, List<FormatNode> children) =>
    ListItemNode(children, ordered: true, number: number);
LinkNode link(String url, [String? text]) => LinkNode(url, text ?? url);
MentionNode mention(String number) => MentionNode(number);

/// (description, input, expected nodes)
typedef Case = (String, String, List<FormatNode>);

void cases(String groupName, List<Case> table) {
  group(groupName, () {
    for (final (name, input, expected) in table) {
      test(name, () => expect(parseWhatsApp(input), expected));
    }
  });
}

/// Writes the nodes back as WhatsApp text. Lists are left out because the
/// bullet character isn't kept.
String source(List<FormatNode> nodes) => nodes.map(_source).join();

String _source(FormatNode node) => switch (node) {
  TextNode(:final text) => text,
  BoldNode(:final children) => '*${source(children)}*',
  ItalicNode(:final children) => '_${source(children)}_',
  StrikeNode(:final children) => '~${source(children)}~',
  QuoteNode(:final children) => '> ${source(children)}',
  ListItemNode() => throw StateError('lists are not in this alphabet'),
  InlineCodeNode(:final text) => '`$text`',
  CodeBlockNode(:final text) => '```$text```',
  LinkNode(:final text) => text,
  MentionNode(:final number) => '@$number',
};

/// Every node's text pieces are merged and non-empty.
void expectTidy(List<FormatNode> nodes) {
  for (var k = 0; k < nodes.length; k++) {
    final node = nodes[k];
    if (node is TextNode) {
      expect(node.text, isNotEmpty, reason: 'empty TextNode in $nodes');
      if (k > 0) {
        expect(nodes[k - 1], isNot(isA<TextNode>()), reason: 'unmerged $nodes');
      }
    }
    if (node is ContainerNode) expectTidy(node.children);
  }
}

void main() {
  test('empty text gives no nodes', () => expect(parseWhatsApp(''), isEmpty));

  cases('each inline marker (R2)', [
    (
      'bold',
      '*bold*',
      [
        b([t('bold')]),
      ],
    ),
    (
      'bold, Arabic',
      '*عريض*',
      [
        b([t('عريض')]),
      ],
    ),
    (
      'italic',
      '_italic_',
      [
        i([t('italic')]),
      ],
    ),
    (
      'italic, Arabic',
      '_مائل_',
      [
        i([t('مائل')]),
      ],
    ),
    (
      'strikethrough',
      '~strike~',
      [
        s([t('strike')]),
      ],
    ),
    (
      'strikethrough, Arabic',
      '~مشطوب~',
      [
        s([t('مشطوب')]),
      ],
    ),
    ('inline code', '`code`', [code('code')]),
    ('inline code, Arabic', '`رمز`', [code('رمز')]),
    (
      'several words',
      '*two words*',
      [
        b([t('two words')]),
      ],
    ),
    (
      'inside a sentence',
      'say *hi* to _all_ now',
      [
        t('say '),
        b([t('hi')]),
        t(' to '),
        i([t('all')]),
        t(' now'),
      ],
    ),
    (
      'inside a sentence, Arabic',
      'قل *مرحبا* للجميع',
      [
        t('قل '),
        b([t('مرحبا')]),
        t(' للجميع'),
      ],
    ),
  ]);

  cases('nesting (R4)', [
    (
      'bold italic',
      '*_bold italic_*',
      [
        b([
          i([t('bold italic')]),
        ]),
      ],
    ),
    (
      'italic bold',
      '_*italic bold*_',
      [
        i([
          b([t('italic bold')]),
        ]),
      ],
    ),
    (
      'three styles',
      '~*_all three_*~',
      [
        s([
          b([
            i([t('all three')]),
          ]),
        ]),
      ],
    ),
    (
      'a style inside a phrase',
      '*bold _and italic_ here*',
      [
        b([
          t('bold '),
          i([t('and italic')]),
          t(' here'),
        ]),
      ],
    ),
    (
      'bold italic, Arabic',
      '*_عريض مائل_*',
      [
        b([
          i([t('عريض مائل')]),
        ]),
      ],
    ),
    (
      'crossed markers: the inner one stays text',
      '*a _b* c_',
      [
        b([t('a _b')]),
        t(' c_'),
      ],
    ),
  ]);

  cases('unmatched markers stay text (R3)', [
    ('no closer', '*bold', [t('*bold')]),
    ('no opener', 'bold*', [t('bold*')]),
    ('space after the opener', 'x * not bold*', [t('x * not bold*')]),
    ('space before the closer', 'x *not bold *', [t('x *not bold *')]),
    ('nothing between', '**', [t('**')]),
    ('a closer followed by a letter', '*no*t', [t('*no*t')]),
    ('no closer, Arabic', '*عريض', [t('*عريض')]),
    ('a lone marker of each kind', '_ ~ `', [t('_ ~ `')]),
  ]);

  cases('markers inside words stay text (R3)', [
    ('asterisks', 'a*b*c', [t('a*b*c')]),
    ('underscores', 'snake_case_name', [t('snake_case_name')]),
    ('tildes', 'file~name~x', [t('file~name~x')]),
    ('a marker pair glued to a word', 'mid*word* end', [t('mid*word* end')]),
    ('asterisks, Arabic', 'كلمة*كلمة*كلمة', [t('كلمة*كلمة*كلمة')]),
  ]);

  cases('* as multiplication stays text (R3)', [
    ('with spaces', '2 * 3 * 4', [t('2 * 3 * 4')]),
    ('without spaces', '2*3*4', [t('2*3*4')]),
    ('Arabic-Indic digits', '٢ * ٣ * ٤', [t('٢ * ٣ * ٤')]),
  ]);

  cases('punctuation around markers (R3, R5)', [
    (
      'brackets',
      '(*bold*)',
      [
        t('('),
        b([t('bold')]),
        t(')'),
      ],
    ),
    (
      'a comma after',
      '*bold*, then',
      [
        b([t('bold')]),
        t(', then'),
      ],
    ),
    (
      'an exclamation mark after',
      '*bold*!',
      [
        b([t('bold')]),
        t('!'),
      ],
    ),
    (
      'an Arabic comma before',
      'مرحبا،*عالم*',
      [
        t('مرحبا،'),
        b([t('عالم')]),
      ],
    ),
    (
      'an Arabic question mark after',
      '*عالم*؟',
      [
        b([t('عالم')]),
        t('؟'),
      ],
    ),
    (
      'an Arabic semicolon after',
      '*عالم*؛ ثم',
      [
        b([t('عالم')]),
        t('؛ ثم'),
      ],
    ),
    (
      'an Arabic question mark before',
      'كلمة؟_مائل_',
      [
        t('كلمة؟'),
        i([t('مائل')]),
      ],
    ),
  ]);

  cases('code gets no formatting (R4)', [
    ('markers in inline code', '`*not bold*`', [code('*not bold*')]),
    (
      'inline code in a sentence',
      'run `a_b_c` now',
      [t('run '), code('a_b_c'), t(' now')],
    ),
    (
      'inline code inside bold',
      '*bold `code` bold*',
      [
        b([t('bold '), code('code'), t(' bold')]),
      ],
    ),
    ('markers in inline code, Arabic', '`*ليس عريضا*`', [code('*ليس عريضا*')]),
    ('markers in a code block', '```*x* _y_ ~z~```', [block('*x* _y_ ~z~')]),
    (
      'a code block over several lines',
      'before\n```\nline 1\n*line 2*\n```\nafter',
      [t('before\n'), block('\nline 1\n*line 2*\n'), t('\nafter')],
    ),
    ('a code block, Arabic', '```سطر *أول*```', [block('سطر *أول*')]),
    ('an unclosed code block', '```abc', [t('```abc')]),
    ('an empty code block stays text', '``````', [t('``````')]),
    ('doubled backticks are not inline code', '``code``', [t('``code``')]),
    ('a doubled opener is not inline code', '``a` b', [t('``a` b')]),
  ]);

  cases('lines', [
    (
      'inline formatting does not cross a line break',
      '*no\nbold*',
      [t('*no\nbold*')],
    ),
    ('plain lines', 'line one\nline two', [t('line one\nline two')]),
  ]);

  cases('quotes (R2)', [
    (
      'a quote',
      '> quoted',
      [
        q([t('quoted')]),
      ],
    ),
    (
      'formatting in a quote',
      '> *bold* quote',
      [
        q([
          b([t('bold')]),
          t(' quote'),
        ]),
      ],
    ),
    (
      'a quote between lines',
      'a\n> quoted\nb',
      [
        t('a\n'),
        q([t('quoted')]),
        t('\nb'),
      ],
    ),
    (
      'a quote, Arabic',
      '> اقتباس',
      [
        q([t('اقتباس')]),
      ],
    ),
    ('no space after >', '>no space', [t('>no space')]),
    ('> inside a line', 'not > a quote', [t('not > a quote')]),
  ]);

  cases('lists (R2)', [
    (
      'a dash item',
      '- item',
      [
        bullet([t('item')]),
      ],
    ),
    (
      'an asterisk item',
      '* item',
      [
        bullet([t('item')]),
      ],
    ),
    (
      'numbered items',
      '1. first\n2. second',
      [
        numbered(1, [t('first')]),
        t('\n'),
        numbered(2, [t('second')]),
      ],
    ),
    (
      'a two-digit number',
      '10. tenth',
      [
        numbered(10, [t('tenth')]),
      ],
    ),
    (
      'formatting in an item',
      '- *bold* item',
      [
        bullet([
          b([t('bold')]),
          t(' item'),
        ]),
      ],
    ),
    (
      'a dash item, Arabic',
      '- عنصر',
      [
        bullet([t('عنصر')]),
      ],
    ),
    (
      'a numbered item, Arabic',
      '1. الأول',
      [
        numbered(1, [t('الأول')]),
      ],
    ),
    ('no space after the dash', '-no space', [t('-no space')]),
    ('no space after the number', '1.no space', [t('1.no space')]),
    ('a dash inside a line', 'text - not a list', [t('text - not a list')]),
  ]);

  cases('links (R5)', [
    (
      'https',
      'see https://example.com ok',
      [t('see '), link('https://example.com'), t(' ok')],
    ),
    ('http', 'http://example.com', [link('http://example.com')]),
    ('upper case', 'HTTPS://EXAMPLE.COM', [link('HTTPS://EXAMPLE.COM')]),
    (
      'underscores in a URL',
      'https://example.com/a_b_c',
      [link('https://example.com/a_b_c')],
    ),
    (
      'an underscore pair in a URL',
      'https://example.com/_private_/x',
      [link('https://example.com/_private_/x')],
    ),
    (
      'an asterisk pair in a URL',
      'https://example.com/*star*/x',
      [link('https://example.com/*star*/x')],
    ),
    (
      'a tilde in a URL',
      'https://example.com/~user',
      [link('https://example.com/~user')],
    ),
    (
      'a URL ending in a marker with no opener',
      'https://example.com/a*b*',
      [link('https://example.com/a*b*')],
    ),
    (
      'a trailing full stop',
      'Visit https://example.com.',
      [t('Visit '), link('https://example.com'), t('.')],
    ),
    (
      'brackets around a URL',
      '(https://example.com/x)',
      [t('('), link('https://example.com/x'), t(')')],
    ),
    (
      'balanced brackets in a URL',
      'https://en.wikipedia.org/wiki/Foo_(bar)',
      [link('https://en.wikipedia.org/wiki/Foo_(bar)')],
    ),
    (
      'balanced brackets in a URL inside brackets',
      '(see https://en.wikipedia.org/wiki/Foo_(bar))',
      [t('(see '), link('https://en.wikipedia.org/wiki/Foo_(bar)'), t(')')],
    ),
    (
      'www',
      'go to www.example.com now',
      [
        t('go to '),
        link('https://www.example.com', 'www.example.com'),
        t(' now'),
      ],
    ),
    ('www alone', 'www.', [t('www.')]),
    ('a scheme alone', 'https://', [t('https://')]),
    // Since M3-11 (R2) a bare domain is a link, and this is one.
    (
      'www glued to a word is a bare domain',
      'awww.example.com',
      [link('https://awww.example.com', 'awww.example.com')],
    ),
    (
      'a link in bold',
      '*https://example.com*',
      [
        b([link('https://example.com')]),
      ],
    ),
    (
      'a link in italic with a full stop',
      '_see https://example.com._',
      [
        i([t('see '), link('https://example.com'), t('.')]),
      ],
    ),
    (
      'a link and an Arabic comma',
      'زوروا https://example.com، شكرا',
      [t('زوروا '), link('https://example.com'), t('، شكرا')],
    ),
    (
      'a www link, Arabic',
      'الرابط www.example.com',
      [t('الرابط '), link('https://www.example.com', 'www.example.com')],
    ),
  ]);

  group('trailing punctuation is not part of a link (R5)', () {
    for (final mark in ['.', ',', '!', '?', ':', ';', '،', '؛', '؟']) {
      test('"$mark"', () {
        expect(parseWhatsApp('https://example.com/x$mark'), [
          link('https://example.com/x'),
          t(mark),
        ]);
      });
    }
  });

  cases('mentions (R5)', [
    ('at the start', '@123456789 hi', [mention('123456789'), t(' hi')]),
    ('after a space', 'hi @123', [t('hi '), mention('123')]),
    (
      'after a space, Arabic',
      'مرحبا @123456',
      [t('مرحبا '), mention('123456')],
    ),
    (
      'in a quote',
      '> @123 said',
      [
        q([mention('123'), t(' said')]),
      ],
    ),
    ('glued to a word', 'a@123', [t('a@123')]),
    ('no digits', '@abc', [t('@abc')]),
    ('an @ alone', '@', [t('@')]),
  ]);

  cases('no links or mentions in code (R4, R5)', [
    (
      'a link in inline code',
      '`https://example.com`',
      [code('https://example.com')],
    ),
    (
      'a link in a code block',
      '```see https://example.com```',
      [block('see https://example.com')],
    ),
    ('a mention in inline code', '`@123`', [code('@123')]),
  ]);

  // Spec M3-11, AC1: Arabic in every kind of line, in code blocks, and
  // mixed with English.
  cases('Arabic lines, code and mixed text (M3-11, AC1)', [
    (
      'numbered items, Arabic',
      '1. أولاً\n2. ثانياً',
      [
        numbered(1, [t('أولاً')]),
        t('\n'),
        numbered(2, [t('ثانياً')]),
      ],
    ),
    (
      'a dash item with bold, Arabic',
      '- *مهم* جداً',
      [
        bullet([
          b([t('مهم')]),
          t(' جداً'),
        ]),
      ],
    ),
    (
      'a code block keeps Arabic markers as text',
      '```*ليس عريضاً* _ولا مائلاً_```',
      [block('*ليس عريضاً* _ولا مائلاً_')],
    ),
    (
      'a code block between Arabic lines',
      'قبل\n```رمز```\nبعد',
      [t('قبل\n'), block('رمز'), t('\nبعد')],
    ),
    (
      'English bold in an Arabic sentence',
      'اجتماع *meeting* غداً',
      [
        t('اجتماع '),
        b([t('meeting')]),
        t(' غداً'),
      ],
    ),
    (
      'Arabic bold in an English sentence',
      'Say *مرحبا* to all',
      [
        t('Say '),
        b([t('مرحبا')]),
        t(' to all'),
      ],
    ),
    ('an underscore inside an Arabic word', 'كلمة_مائلة_', [t('كلمة_مائلة_')]),
    (
      'a bare domain in Arabic bold',
      '*موقعنا example.com*',
      [
        b([t('موقعنا '), link('https://example.com', 'example.com')]),
      ],
    ),
    (
      'a mention in an Arabic quote',
      '> شكراً @15550001111',
      [
        q([t('شكراً '), mention('15550001111')]),
      ],
    ),
  ]);

  group('robustness (R6)', () {
    test('20,000 alternating markers parse in under 50 ms', () {
      // Tests run in JIT debug mode on shared CI machines, where one run can
      // stall on garbage collection or a busy core (218 ms once on Windows
      // for a parse that takes under 1 ms). So: warm up on the real inputs,
      // then check the best of five runs. A slow algorithm fails every run.
      final inputs = ['*_' * 10000, '*_~`' * 5000, '_*' * 10000];
      inputs.forEach(parseWhatsApp);
      for (final input in inputs) {
        final runs = <int>[];
        for (var k = 0; k < 5; k++) {
          final watch = Stopwatch()..start();
          parseWhatsApp(input);
          runs.add(watch.elapsedMilliseconds);
        }
        expect(
          runs.reduce(min),
          lessThan(50),
          reason: 'input starting ${input.substring(0, 8)}: runs $runs ms',
        );
      }
    });

    test('random input never throws and gives tidy nodes', () {
      const pieces = [
        'a', 'ب', ' ', '\n', '*', '_', '~', '`', '```', '>', '> ', '- ', //
        '1. ', '12', '.', ',', '،', '؟', '(', ')', '@', '@12', 'https://',
        'https://e.com/a_b', 'www.', 'www.x.org', '😀', '\uD800', '\u{2067}',
      ];
      final random = Random(9);
      for (var n = 0; n < 3000; n++) {
        final input = List.generate(
          random.nextInt(24),
          (_) => pieces[random.nextInt(pieces.length)],
        ).join();
        final nodes = parseWhatsApp(input);
        expectTidy(nodes);
      }
    });

    test('inline-only input reads back to the same text', () {
      const pieces = [
        'a', 'ب', ' ', '*', '_', '~', '`', '```', '.', ',', '؟', '(', ')', //
        '@12', 'https://e.com/a_b*', 'www.x.org',
      ];
      final random = Random(7);
      for (var n = 0; n < 3000; n++) {
        final input =
            'x${List.generate(random.nextInt(20), (_) => pieces[random.nextInt(pieces.length)]).join()}';
        expect(source(parseWhatsApp(input)), input, reason: input);
      }
    });
  });
}
