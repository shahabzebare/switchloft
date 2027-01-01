// Spec M3-11, design notes: a message's text is parsed once, and again
// only when it changes, so scrolling never parses again.
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/text/whatsapp_format.dart';
import 'package:switchloft/features/thread/format/parsed_text.dart';

void main() {
  late int parses;
  setUp(() => parses = ParsedTextCache.debugParses);
  int parsed() => ParsedTextCache.debugParses - parses;

  test('the same message and text parse once', () {
    final cache = ParsedTextCache(capacity: 10);
    final first = cache.of(1, '*hi*');
    final again = cache.of(1, '*hi*');
    expect(first, [
      const BoldNode([TextNode('hi')]),
    ]);
    expect(identical(first, again), isTrue);
    expect(parsed(), 1);
  });

  test('an edited text parses again', () {
    final cache = ParsedTextCache(capacity: 10);
    cache.of(1, 'first');
    expect(cache.of(1, '_second_'), [
      const ItalicNode([TextNode('second')]),
    ]);
    expect(parsed(), 2);
  });

  test('past its capacity it forgets the message used longest ago', () {
    final cache = ParsedTextCache(capacity: 2);
    cache
      ..of(1, 'a')
      ..of(2, 'b')
      ..of(1, 'a') // 1 is now the newest use
      ..of(3, 'c'); // forgets 2
    expect(parsed(), 3);
    cache.of(1, 'a');
    expect(parsed(), 3);
    cache.of(2, 'b');
    expect(parsed(), 4);
  });
}
