import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/spikes/thread/thread_controller.dart';

import 'fake_thread_source.dart';

void main() {
  List<int> pks(ThreadController c) => [for (final m in c.messages) m.pk];

  test('the first load asks for the newest page of 50 (R3)', () async {
    final source = FakeThreadSource(120);
    final controller = ThreadController(source);
    await controller.loadOlder();
    expect(source.requests, [(null, 50)]);
    expect(controller.messages, hasLength(50));
    expect(controller.messages.first.pk, 120);
    expect(controller.messages.last.pk, 71);
  });

  test('older pages ask before the oldest loaded pk and append (R3)', () async {
    final source = FakeThreadSource(120);
    final controller = ThreadController(source);
    await controller.loadOlder();
    await controller.loadOlder();
    expect(source.requests, [(null, 50), (71, 50)]);
    expect(pks(controller), [for (var pk = 120; pk > 20; pk--) pk]);
  });

  test('stops at the oldest message (R3)', () async {
    final source = FakeThreadSource(120);
    final controller = ThreadController(source);
    for (var i = 0; i < 5; i++) {
      await controller.loadOlder();
    }
    expect(source.requests, hasLength(3), reason: '50 + 50 + 20');
    expect(controller.reachedOldest, isTrue);
    expect(controller.messages.last.pk, 1);
  });

  test('an empty page also means the oldest was reached (R3)', () async {
    final source = FakeThreadSource(100);
    final controller = ThreadController(source);
    for (var i = 0; i < 5; i++) {
      await controller.loadOlder();
    }
    expect(source.requests, hasLength(3), reason: '50 + 50 + an empty page');
    expect(controller.reachedOldest, isTrue);
  });

  test('keeps at most one request in flight (R3)', () async {
    final source = FakeThreadSource(500, manual: true);
    final controller = ThreadController(source);
    final first = controller.loadOlder();
    final second = controller.loadOlder();
    expect(controller.loading, isTrue);
    expect(source.requests, hasLength(1));
    source.completeNext();
    await first;
    await second;
    expect(controller.loading, isFalse);
    expect(controller.messages, hasLength(50));
  });

  test('a failed page is kept as the error, and a retry clears it', () async {
    final source = FakeThreadSource(120)..failNext = StateError('disk');
    final controller = ThreadController(source);
    await controller.loadOlder();
    expect(controller.error, isA<StateError>());
    expect(controller.messages, isEmpty);
    expect(controller.reachedOldest, isFalse);

    await controller.loadOlder();
    expect(source.requests, hasLength(1), reason: 'no retry while failed');

    await controller.retry();
    expect(controller.error, isNull);
    expect(controller.messages, hasLength(50));
  });

  test('a new message goes first, with the next pk (R5)', () async {
    final controller = ThreadController(FakeThreadSource(120));
    await controller.loadOlder();
    final added = controller.addMessage('hello');
    expect(added.pk, 121);
    expect(added.fromMe, isTrue);
    expect(added.body, 'hello');
    expect(controller.messages.first, same(added));
    expect(controller.messages, hasLength(51));
  });

  test(
    'a new message needs the history first: its pk would be unknown',
    () async {
      final source = FakeThreadSource(120)..failNext = StateError('disk');
      final controller = ThreadController(source);
      expect(controller.canAddMessage, isFalse);
      expect(() => controller.addMessage('too early'), throwsStateError);
      await controller.loadOlder(); // fails
      expect(controller.canAddMessage, isFalse);
      await controller.retry();
      expect(controller.canAddMessage, isTrue);
      expect(controller.addMessage('now').pk, 121);
    },
  );

  test('newCount counts messages added since it opened (R2, R5)', () async {
    final controller = ThreadController(FakeThreadSource(120));
    await controller.loadOlder();
    expect(controller.newCount, 0);
    controller
      ..addMessage('a')
      ..addMessage('b');
    await controller.loadOlder();
    expect(controller.newCount, 2);
    expect(controller.messages.take(2).map((m) => m.body), ['b', 'a']);
  });

  test('indexOfPk finds every loaded message and nothing else (R2)', () async {
    final controller = ThreadController(FakeThreadSource(120));
    await controller.loadOlder();
    await controller.loadOlder();
    controller.addMessage('new');
    for (var i = 0; i < controller.messages.length; i++) {
      expect(controller.indexOfPk(controller.messages[i].pk), i);
    }
    expect(controller.indexOfPk(5), isNull);
    expect(controller.indexOfPk(999), isNull);
  });

  test('listeners hear about loads and new messages', () async {
    final controller = ThreadController(FakeThreadSource(120));
    var calls = 0;
    controller.addListener(() => calls++);
    await controller.loadOlder();
    expect(calls, 2, reason: 'loading starts, then the page arrives');
    controller.addMessage('x');
    expect(calls, 3);
  });

  test('a page that arrives after dispose is dropped', () async {
    final source = FakeThreadSource(120, manual: true);
    final controller = ThreadController(source);
    final load = controller.loadOlder();
    controller.dispose();
    source.completeNext();
    await load; // must not throw "used after being disposed"
  });
}
