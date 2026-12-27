// The FakeCoreApi's thread calls and the generated history (spec M3-10,
// D2): what the thread's tests and integration runs rely on.
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

List<int> _pks(MessagePage page) => [for (final m in page.items) m.pk];

/// The local calendar day of [ts], in Unix seconds.
DateTime _day(int ts) {
  final time = DateTime.fromMillisecondsSinceEpoch(ts * 1000);
  return DateTime(time.year, time.month, time.day);
}

void main() {
  final end = DateTime(2026, 12, 20, 18);

  group('fakeHistory', () {
    final history = fakeHistory(_chat, count: 2000, end: end);

    test('is the same on every call, oldest first, with row ids in order', () {
      expect(fakeHistory(_chat, count: 2000, end: end), history);
      expect(history, hasLength(2000));
      expect(history.first.pk, 1);
      expect(
        [for (final m in history) m.pk],
        [for (var i = 1; i <= 2000; i++) i],
      );
      for (var i = 1; i < history.length; i++) {
        expect(history[i].ts, greaterThanOrEqualTo(history[i - 1].ts));
      }
      expect(history.last.ts, end.millisecondsSinceEpoch ~/ 1000);
    });

    test('spans about two years, with busy days and empty ones', () {
      final span = Duration(seconds: history.last.ts - history.first.ts);
      expect(span.inDays, inInclusiveRange(700, 731));
      final days = <DateTime, int>{};
      for (final m in history) {
        days.update(_day(m.ts), (n) => n + 1, ifAbsent: () => 1);
      }
      expect(days.values.any((n) => n >= 5), isTrue, reason: 'busy days');
      final first = _day(history.first.ts);
      final all = _day(history.last.ts).difference(first).inDays + 1;
      expect(days.length, lessThan(all), reason: 'days without messages');
    });

    test('has both directions, English and Arabic of mixed lengths, and '
        'replies to earlier messages of the chat', () {
      expect(history.where((m) => m.fromMe), isNotEmpty);
      expect(history.where((m) => !m.fromMe), isNotEmpty);
      final arabic = RegExp('[\u0600-\u06FF]');
      expect(history.where((m) => arabic.hasMatch(m.body!)), isNotEmpty);
      expect(history.where((m) => !arabic.hasMatch(m.body!)), isNotEmpty);
      final lengths = {for (final m in history) m.body!.length};
      expect(lengths.reduce((a, b) => a < b ? a : b), lessThan(20));
      expect(lengths.reduce((a, b) => a > b ? a : b), greaterThan(150));
      final ids = {for (final m in history) m.msgId: m.pk};
      final replies = [
        for (final m in history)
          if (m.quoted case final quoted?) (m, quoted),
      ];
      expect(replies, isNotEmpty);
      for (final (reply, quoted) in replies) {
        expect(ids[quoted.msg!.msgId], lessThan(reply.pk));
      }
    });
  });

  group('the thread calls', () {
    late FakeCoreApi core;
    late List<MessageDto> history;

    setUp(() {
      history = fakeHistory(_chat, count: 120, end: end);
      core = FakeCoreApi(history: {_chat: history});
    });

    test('older without a cursor is the newest page, oldest first; older '
        'pages go back to the start, which has no older cursor', () async {
      final newest = await core.messages(
        _chat,
        dir: Direction.older,
        limit: 50,
      );
      expect(_pks(newest), [for (var pk = 71; pk <= 120; pk++) pk]);
      expect(newest.newer, isNull);
      expect(newest.older, isNotNull);
      final second = await core.messages(
        _chat,
        cursor: newest.older,
        dir: Direction.older,
        limit: 50,
      );
      expect(_pks(second), [for (var pk = 21; pk <= 70; pk++) pk]);
      expect(second.newer, isNotNull);
      final last = await core.messages(
        _chat,
        cursor: second.older,
        dir: Direction.older,
        limit: 50,
      );
      expect(_pks(last), [for (var pk = 1; pk <= 20; pk++) pk]);
      expect(last.older, isNull, reason: 'the start of the history');
      expect(core.messagesCalls.map((c) => c.cursor), [
        null,
        newest.older,
        second.older,
      ]);
    });

    test('newer pages go on from a cursor to the newest, which has no newer '
        'cursor; the cursors are opaque text', () async {
      final older = await core.messages(_chat, dir: Direction.newer, limit: 50);
      expect(_pks(older), [for (var pk = 1; pk <= 50; pk++) pk]);
      expect(older.older, isNull);
      final next = await core.messages(
        _chat,
        cursor: older.newer,
        dir: Direction.newer,
        limit: 60,
      );
      expect(_pks(next), [for (var pk = 51; pk <= 110; pk++) pk]);
      final last = await core.messages(
        _chat,
        cursor: next.newer,
        dir: Direction.newer,
        limit: 60,
      );
      expect(_pks(last), [for (var pk = 111; pk <= 120; pk++) pk]);
      expect(last.newer, isNull);
      expect(int.tryParse(next.newer!.value), isNull);
    });

    test('around a message: the radius on each side, with cursors both '
        'ways; a message it does not have is NotCached', () async {
      final page = await core.messagesAround(
        _chat,
        MsgRef(
          serverId: _chat.serverId,
          session: _chat.session,
          msgId: history[59].msgId,
        ),
        radius: 25,
      );
      expect(_pks(page), [for (var pk = 35; pk <= 85; pk++) pk]);
      expect(page.older, isNotNull);
      expect(page.newer, isNotNull);
      expect(core.messagesAroundCalls.single.radius, 25);
      await expectLater(
        core.messagesAround(
          _chat,
          const MsgRef(serverId: 'server-1', session: 'default', msgId: 'x'),
          radius: 25,
        ),
        throwsA(
          isA<BridgeError>().having((e) => e.code, 'code', ErrorCode.notCached),
        ),
      );
    });

    test('at or after a time: the first message from then, or none', () async {
      final ts = history[40].ts;
      final found = await core.messageAtOrAfter(_chat, ts);
      final first = history.firstWhere((m) => m.ts >= ts);
      expect(found?.msgId, first.msgId);
      expect(await core.messageAtOrAfter(_chat, history.last.ts + 1), isNull);
      expect(core.messageAtOrAfterCalls.first.ts, ts);
    });

    test('rows: the asked messages of the chat in its order, each once; '
        'more than 200 is InvalidInput', () async {
      final rows = await core.messageRows(_chat, [90, 3, 9999, 3, 40]);
      expect([for (final m in rows) m.pk], [3, 40, 90]);
      expect(core.messageRowsCalls.single.pks, [90, 3, 9999, 3, 40]);
      await expectLater(
        core.messageRows(_chat, List.generate(201, (i) => i + 1)),
        throwsA(
          isA<BridgeError>().having(
            (e) => e.code,
            'code',
            ErrorCode.invalidInput,
          ),
        ),
      );
    });

    test('with answerDelay, every thread call answers in a later event, '
        'never in the microtasks of the turn that asked', () async {
      core.answerDelay = const Duration(milliseconds: 5);
      final msg = MsgRef(
        serverId: _chat.serverId,
        session: _chat.session,
        msgId: history[50].msgId,
      );
      var came = 0;
      void count(Object? _) => came++;
      unawaited(
        core.messages(_chat, dir: Direction.older, limit: 10).then(count),
      );
      unawaited(core.messagesAround(_chat, msg, radius: 5).then(count));
      unawaited(core.messageAtOrAfter(_chat, history[60].ts).then(count));
      unawaited(core.messageRows(_chat, [history[70].pk]).then(count));
      for (var i = 0; i < 20; i++) {
        await Future<void>.microtask(() {});
      }
      expect(came, 0, reason: 'answered in the microtasks');
      await Future<void>.delayed(const Duration(milliseconds: 20));
      expect(came, 4);
    });

    test('a hold keeps a page until it is released', () async {
      final hold = core.holdMessages = Completer<void>();
      var came = false;
      unawaited(
        core
            .messages(_chat, dir: Direction.older, limit: 10)
            .then((_) => came = true),
      );
      await Future<void>.delayed(Duration.zero);
      expect(came, isFalse);
      core.holdMessages = null;
      hold.complete();
      await Future<void>.delayed(Duration.zero);
      expect(came, isTrue);
    });
  });
}
