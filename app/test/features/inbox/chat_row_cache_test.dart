// The inbox's LRU of rows (spec M3-09, design notes; plan §5.2).
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/inbox/state/chat_row_cache.dart';

void main() {
  final a = fakeChat(pk: 1);
  final b = fakeChat(pk: 2);
  final c = fakeChat(pk: 3);

  test('keeps at most its capacity, dropping the row read longest ago', () {
    final cache = ChatRowCache(capacity: 2)
      ..put(a)
      ..put(b)
      ..put(c);
    expect(cache.length, 2);
    expect(cache[a.chat], isNull);
    expect(cache[b.chat], b);
    expect(cache[c.chat], c);
  });

  test('a read makes a row the newest', () {
    final cache = ChatRowCache(capacity: 2)
      ..put(a)
      ..put(b);
    expect(cache[a.chat], a);
    cache.put(c);
    expect(cache.contains(a.chat), isTrue);
    expect(cache.contains(b.chat), isFalse, reason: 'b was read longest ago');
  });

  test('contains is no read', () {
    final cache = ChatRowCache(capacity: 2)
      ..put(a)
      ..put(b);
    expect(cache.contains(a.chat), isTrue);
    cache.put(c);
    expect(cache.contains(a.chat), isFalse);
  });

  test('peek is no read: it finds the row and keeps the order', () {
    final cache = ChatRowCache(capacity: 2)
      ..put(a)
      ..put(b);
    expect(cache.peek(a.chat), a);
    expect(cache.peek(c.chat), isNull);
    cache.put(c);
    expect(cache.contains(a.chat), isFalse, reason: 'a was read longest ago');
    expect(cache.peek(b.chat), b);
  });

  test("a chat's new row replaces its old one, without growing", () {
    final newer = fakeChat(pk: 1, lastTs: 9, displayName: 'Renamed');
    final cache = ChatRowCache(capacity: 2)
      ..put(a)
      ..put(newer);
    expect(cache.length, 1);
    expect(cache[a.chat], newer);
  });

  test('remove and clear forget rows', () {
    final cache = ChatRowCache()
      ..put(a)
      ..put(b)
      ..remove(a.chat);
    expect(cache[a.chat], isNull);
    expect(cache.length, 1);
    cache.clear();
    expect(cache.length, 0);
  });

  test('holds about 500 rows by default (design notes)', () {
    final cache = ChatRowCache();
    for (var pk = 1; pk <= 600; pk++) {
      cache.put(fakeChat(pk: pk));
    }
    expect(cache.capacity, 500);
    expect(cache.length, 500);
    expect(cache.contains(fakeChat(pk: 100).chat), isFalse);
    expect(cache.contains(fakeChat(pk: 101).chat), isTrue);
  });
}
