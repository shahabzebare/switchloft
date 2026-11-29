import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/spikes/thread/thread_controller.dart';
import 'package:switchloft/src/rust/api/spike.dart';

import 'fake_thread_source.dart';

void main() {
  List<int> pks(ThreadController c) => [for (final m in c.messages) m.pk];
  List<int> pksOf(Iterable<SpikeMessageDto> list) => [
    for (final m in list) m.pk,
  ];

  test('pages are 50 messages, and a jump loads 50 on each side', () {
    final controller = ThreadController(FakeThreadSource(10));
    expect(controller.pageSize, 50);
    expect(controller.radius, 50);
  });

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

  test('the screen opens live: the newest page, with nothing newer', () async {
    final controller = ThreadController(FakeThreadSource(120));
    await controller.loadOlder();
    expect(controller.live, isTrue);
    expect(controller.reachedNewest, isTrue);
    expect(controller.target, isNull);
    expect(pksOf(controller.older).first, 120);
    expect(controller.newer, isEmpty);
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

  test('new messages go below the centre, oldest first (R2, R5)', () async {
    final controller = ThreadController(FakeThreadSource(120));
    await controller.loadOlder();
    expect(controller.newer, isEmpty);
    controller
      ..addMessage('a')
      ..addMessage('b');
    await controller.loadOlder();
    expect(controller.newer.map((m) => m.body), ['a', 'b']);
    expect(pksOf(controller.older).first, 120);
  });

  test(
    'olderIndexOf and newerIndexOf find every loaded message (R2)',
    () async {
      final controller = ThreadController(FakeThreadSource(120));
      await controller.loadOlder();
      await controller.loadOlder();
      controller
        ..addMessage('new')
        ..addMessage('newer');
      for (var i = 0; i < controller.older.length; i++) {
        expect(controller.olderIndexOf(controller.older[i].pk), i);
        expect(controller.newerIndexOf(controller.older[i].pk), isNull);
      }
      for (var i = 0; i < controller.newer.length; i++) {
        expect(controller.newerIndexOf(controller.newer[i].pk), i);
        expect(controller.olderIndexOf(controller.newer[i].pk), isNull);
      }
      expect(controller.olderIndexOf(5), isNull);
      expect(controller.newerIndexOf(999), isNull);
    },
  );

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

  group('jump-to (P0-11)', () {
    test(
      'a jump loads the target with up to 50 messages each side (R1, R2)',
      () async {
        final source = FakeThreadSource(10000);
        final controller = ThreadController(source);
        await controller.loadOlder();
        final generation = controller.generation;

        expect(await controller.jumpTo(5000), isTrue);
        expect(source.aroundRequests, [(5000, 50)]);
        expect(controller.target, 5000);
        expect(controller.generation, greaterThan(generation));
        // Below the centre: the target, then newer messages, oldest first.
        expect(pksOf(controller.newer), [
          for (var pk = 5000; pk <= 5050; pk++) pk,
        ]);
        // The centre: older messages, newest first.
        expect(pksOf(controller.older), [
          for (var pk = 4999; pk >= 4950; pk--) pk,
        ]);
        expect(controller.reachedOldest, isFalse);
        expect(controller.reachedNewest, isFalse);
        expect(controller.live, isFalse);
        expect(pks(controller), [for (var pk = 5050; pk >= 4950; pk--) pk]);
      },
    );

    test(
      'after a jump, newer pages ask after the newest loaded pk (R3)',
      () async {
        final source = FakeThreadSource(10000);
        final controller = ThreadController(source);
        await controller.jumpTo(5000);
        await controller.loadNewer();
        await controller.loadNewer();
        expect(source.newerRequests, [(5050, 50), (5100, 50)]);
        expect(pksOf(controller.newer).last, 5150);
        expect(pksOf(controller.newer).first, 5000, reason: 'appended');
      },
    );

    test(
      'after a jump, older pages ask before the oldest loaded pk (R3)',
      () async {
        final source = FakeThreadSource(10000);
        final controller = ThreadController(source);
        await controller.jumpTo(5000);
        await controller.loadOlder();
        expect(source.requests, [(4950, 50)]);
        expect(pksOf(controller.older).last, 4900);
      },
    );

    test('a jump to the oldest message pages older from the target', () async {
      final source = FakeThreadSource(10000);
      final controller = ThreadController(source);
      await controller.jumpTo(1);
      expect(controller.older, isEmpty);
      expect(controller.reachedOldest, isTrue);
      await controller.loadOlder();
      expect(source.requests, isEmpty, reason: 'nothing older');
    });

    test('newer paging stops at the newest message, and then the thread is '
        'live (R4)', () async {
      final source = FakeThreadSource(10000);
      final controller = ThreadController(source);
      await controller.jumpTo(9900);
      expect(controller.live, isFalse);
      expect(controller.canAddMessage, isFalse, reason: 'next pk unknown');
      await controller.loadNewer(); // 9951-10000: a full page
      expect(controller.live, isFalse);
      await controller.loadNewer(); // empty: the newest is loaded
      expect(controller.reachedNewest, isTrue);
      expect(controller.live, isTrue);
      await controller.loadNewer();
      expect(source.newerRequests, hasLength(2));

      // Live again: a new message goes at the bottom with the next pk.
      expect(controller.canAddMessage, isTrue);
      expect(controller.addMessage('hi').pk, 10001);
      expect(controller.newer.last.pk, 10001);
    });

    test('a jump near the newest message is live at once (R4)', () async {
      final controller = ThreadController(FakeThreadSource(10000));
      await controller.jumpTo(9990);
      expect(controller.reachedNewest, isTrue);
      expect(controller.live, isTrue);
      expect(controller.newer.last.pk, 10000);
    });

    test('a page asked for before a jump is dropped when it arrives', () async {
      final source = FakeThreadSource(10000, manual: true);
      final controller = ThreadController(source);
      final first = controller.loadOlder();
      source.completeNext(FakeRequest.page);
      await first;
      final stale = controller.loadOlder(); // before 9951
      final jump = controller.jumpTo(5000);
      source.completeNext(FakeRequest.around);
      await jump;
      source.completeNext(FakeRequest.page);
      await stale;
      expect(pksOf(controller.older).first, 4999);
      expect(pksOf(controller.older).last, 4950);
      expect(controller.loading, isFalse);
      // And a new older page can start.
      final next = controller.loadOlder();
      expect(source.requests.last, (4950, 50));
      source.completeNext(FakeRequest.page);
      await next;
    });

    test('when two jumps overlap, the last one wins', () async {
      final source = FakeThreadSource(10000, manual: true);
      final controller = ThreadController(source);
      final first = controller.jumpTo(100);
      final second = controller.jumpTo(200);
      source.completeNext(FakeRequest.around);
      source.completeNext(FakeRequest.around);
      expect(await first, isFalse);
      expect(await second, isTrue);
      expect(controller.target, 200);
    });

    test('a failed jump keeps the thread and reports the error', () async {
      final source = FakeThreadSource(10000);
      final controller = ThreadController(source);
      await controller.loadOlder();
      final generation = controller.generation;
      expect(await controller.jumpTo(20000), isFalse);
      expect(controller.error, isA<StateError>());
      expect(controller.generation, generation);
      expect(pksOf(controller.older).first, 10000);
    });

    test('showLatest goes back to the newest page, live (R5)', () async {
      final source = FakeThreadSource(10000);
      final controller = ThreadController(source);
      await controller.jumpTo(5000);
      final generation = controller.generation;
      await controller.showLatest();
      expect(controller.generation, greaterThan(generation));
      expect(controller.target, isNull);
      expect(controller.live, isTrue);
      expect(controller.newer, isEmpty);
      expect(pksOf(controller.older).first, 10000);
      expect(controller.older, hasLength(50));
      expect(source.requests.last, (null, 50));
    });
  });
}
