// The message window (spec M3-10, R2, R3, R9, AC6): the loaded pages of a
// thread, the two slivers' entries around the anchor, the date separators,
// and the cap.
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';
import 'package:switchloft/features/thread/state/message_window.dart';

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

/// The Unix seconds of [day] at [hour] local time.
int _at(DateTime day, int hour) =>
    DateTime(day.year, day.month, day.day, hour).millisecondsSinceEpoch ~/ 1000;

/// A page of [messages] with these cursors.
MessagePage _page(List<MessageDto> messages, {String? older, String? newer}) =>
    MessagePage(
      items: messages,
      older: older == null ? null : Cursor(value: older),
      newer: newer == null ? null : Cursor(value: newer),
    );

/// The message keys of [entries], without the date separators.
List<int> _messages(List<int> entries) => [
  for (final key in entries)
    if (!ThreadLayout.isDay(key)) key,
];

MsgRef _ref(MessageDto message) => MsgRef(
  serverId: _chat.serverId,
  session: _chat.session,
  msgId: message.msgId,
);

void main() {
  final day1 = DateTime(2026, 3, 1);
  final day2 = DateTime(2026, 3, 2);
  final day4 = DateTime(2026, 3, 4);

  group('the two slivers around the anchor (R2)', () {
    test('the newest page opens with every message above the anchor, '
        'newest first, and nothing below it', () {
      final window = MessageWindow()
        ..replace(
          _page([
            fakeMessage(pk: 1, ts: _at(day1, 9)),
            fakeMessage(pk: 2, ts: _at(day1, 10)),
            fakeMessage(pk: 3, ts: _at(day2, 9)),
          ], older: 'o1'),
        );
      expect(_messages(window.layout.older), [3, 2, 1]);
      expect(window.layout.newer, isEmpty);
      expect(window.reachedNewest, isTrue);
      expect(window.reachedOldest, isFalse);
      expect(window.olderCursor?.value, 'o1');
      expect(window.length, 3);
    });

    test('an older page goes at the end of the older sliver: no loaded '
        'entry changes its index', () {
      final window = MessageWindow()
        ..replace(
          _page([
            fakeMessage(pk: 3, ts: _at(day2, 9)),
            fakeMessage(pk: 4, ts: _at(day2, 10)),
          ], older: 'o3'),
        );
      final before = window.layout.older;
      window.addOlder(
        _page([
          fakeMessage(pk: 1, ts: _at(day1, 9)),
          fakeMessage(pk: 2, ts: _at(day1, 10)),
        ], newer: 'n2'),
      );
      expect(window.layout.older.sublist(0, before.length), before);
      expect(_messages(window.layout.older), [4, 3, 2, 1]);
      expect(window.reachedOldest, isTrue);
      expect([for (final m in window.messages) m.pk], [1, 2, 3, 4]);
    });

    test('a jump puts the target first below the centre, its day above it, '
        'and newer pages and live messages go at the end of the newer '
        'sliver', () {
      final window = MessageWindow()
        ..replace(
          _page(
            [
              fakeMessage(pk: 1, ts: _at(day1, 9)),
              fakeMessage(pk: 2, ts: _at(day2, 9)),
              fakeMessage(pk: 3, ts: _at(day2, 10)),
            ],
            older: 'o1',
            newer: 'n3',
          ),
          anchorPk: 2,
        );
      expect(window.layout.newer.first, 2);
      expect(window.layout.older.first, ThreadLayout.dayKey(day2));
      expect(_messages(window.layout.older), [1]);
      expect(window.reachedNewest, isFalse);
      final before = window.layout.newer;
      window.addNewer(
        _page([fakeMessage(pk: 4, ts: _at(day4, 9))], older: 'o4'),
      );
      expect(window.layout.newer.sublist(0, before.length), before);
      expect(window.reachedNewest, isTrue);
      window.addLive([fakeMessage(pk: 5, ts: _at(day4, 11))]);
      expect(_messages(window.layout.newer), [2, 3, 4, 5]);
      expect(window.layout.newerIndexOf(5), window.layout.newer.length - 1);
    });

    test('live messages in the opened layout go below the centre, so the '
        'older sliver keeps its indices', () {
      final window = MessageWindow()
        ..replace(_page([fakeMessage(pk: 1, ts: _at(day1, 9))]));
      final older = window.layout.older;
      window.addLive([
        fakeMessage(pk: 2, ts: _at(day1, 10)),
        fakeMessage(pk: 3, ts: _at(day2, 8)),
      ]);
      expect(window.layout.older, older);
      expect(window.layout.newer, [2, ThreadLayout.dayKey(day2), 3]);
    });

    test('an update replaces the DTOs in place, and keeps the layout', () {
      final window = MessageWindow()
        ..replace(
          _page([
            fakeMessage(pk: 1, ts: _at(day1, 9)),
            fakeMessage(pk: 2, ts: _at(day1, 10)),
          ]),
        );
      final layout = window.layout;
      final edited = fakeMessage(pk: 2, ts: _at(day1, 10), body: 'edited');
      expect(window.update([edited, fakeMessage(pk: 9)]), isTrue);
      expect(window.message(2), same(edited));
      expect(window.contains(9), isFalse);
      expect(window.layout, same(layout));
    });

    test('a message inside the loaded range goes where it sorts', () {
      final window = MessageWindow()
        ..replace(
          _page([
            fakeMessage(pk: 1, ts: _at(day1, 9)),
            fakeMessage(pk: 3, ts: _at(day1, 11)),
          ]),
        );
      expect(
        window.insertWithin(fakeMessage(pk: 2, ts: _at(day1, 10))),
        isTrue,
      );
      expect([for (final m in window.messages) m.pk], [1, 2, 3]);
      expect(
        window.insertWithin(fakeMessage(pk: 0, ts: _at(day1, 8))),
        isFalse,
      );
    });
  });

  group('date separators (R3)', () {
    test('one above the first message of each local day; the oldest loaded '
        'message has one only once the chat has nothing older', () {
      final window = MessageWindow()
        ..replace(
          _page([
            fakeMessage(pk: 1, ts: _at(day1, 9)),
            fakeMessage(pk: 2, ts: _at(day1, 22)),
            fakeMessage(pk: 3, ts: _at(day2, 7)),
            fakeMessage(pk: 4, ts: _at(day4, 7)),
          ], older: 'o1'),
        );
      expect(window.layout.older.reversed, [
        1,
        2,
        ThreadLayout.dayKey(day2),
        3,
        ThreadLayout.dayKey(day4),
        4,
      ]);
      window.addOlder(_page([fakeMessage(pk: 0, ts: _at(day1, 8))]));
      expect(window.layout.older.reversed.take(2), [
        ThreadLayout.dayKey(day1),
        0,
      ]);
      expect(ThreadLayout.dayOf(ThreadLayout.dayKey(day4)), day4);
    });
  });

  group('the cap (R9)', () {
    late FakeCoreApi core;
    late List<MessageDto> history;

    setUp(() {
      history = fakeHistory(
        _chat,
        count: 10000,
        end: DateTime(2026, 12, 20, 18),
      );
      core = FakeCoreApi(history: {_chat: history});
    });

    test('paging through 10,000 messages to the oldest and back to the '
        'newest never holds more than 600, and sees each message once each '
        'way (AC6)', () async {
      final window = MessageWindow();
      window.replace(
        await core.messages(_chat, dir: Direction.older, limit: 50),
      );
      final seenUp = [for (final m in window.messages.reversed) m.pk];
      var reanchors = 0;
      while (!window.reachedOldest) {
        // The user is at the top: the oldest loaded messages show.
        final top = window.messages.take(3).toList();
        final page = await core.messages(
          _chat,
          cursor: window.olderCursor,
          dir: Direction.older,
          limit: 50,
        );
        window.addOlder(page);
        seenUp.addAll([for (final m in page.items.reversed) m.pk]);
        final trimmed = window.trim(
          firstVisible: top.first.pk,
          lastVisible: top.last.pk,
          anchor: (pk: top.last.pk, shift: -100),
        );
        if (trimmed.reanchored) reanchors++;
        expect(window.length, lessThanOrEqualTo(kMessageWindowCap));
        expect(window.contains(top.first.pk), isTrue);
      }
      expect(seenUp, [for (var pk = 10000; pk >= 1; pk--) pk]);
      expect(reanchors, greaterThan(0), reason: 'the newest pages went');
      expect(window.reachedNewest, isFalse);

      final seenDown = [for (final m in window.messages) m.pk];
      while (!window.reachedNewest) {
        final bottom = window.messages.reversed.take(3).toList();
        final page = await core.messages(
          _chat,
          cursor: window.newerCursor,
          dir: Direction.newer,
          limit: 50,
        );
        window.addNewer(page);
        seenDown.addAll([for (final m in page.items) m.pk]);
        window.trim(
          firstVisible: bottom.last.pk,
          lastVisible: bottom.first.pk,
          anchor: (pk: bottom.last.pk, shift: 100),
        );
        expect(window.length, lessThanOrEqualTo(kMessageWindowCap));
      }
      expect(seenDown, [for (var pk = 1; pk <= 10000; pk++) pk]);
      expect(window.newest?.pk, 10000);
    });

    test(
      'pages far from the screen go first, and a page that shows stays',
      () async {
        final window = MessageWindow(cap: 100);
        window.replace(
          await core.messages(_chat, dir: Direction.older, limit: 50),
        );
        for (var i = 0; i < 2; i++) {
          window.addOlder(
            await core.messages(
              _chat,
              cursor: window.olderCursor,
              dir: Direction.older,
              limit: 50,
            ),
          );
        }
        expect(window.length, 150);
        // The newest messages show: the oldest page goes, at the far end of
        // the older sliver, with no re-anchor.
        final layout = window.layout;
        final shown = window.messages.last.pk;
        final result = window.trim(firstVisible: shown, lastVisible: shown);
        expect(result.reanchored, isFalse);
        expect(window.length, 100);
        expect(window.messages.first.pk, history[history.length - 100].pk);
        expect(
          window.layout.older,
          layout.older.sublist(0, window.layout.older.length),
        );
        // Its cursor brings exactly that page back.
        final back = await core.messages(
          _chat,
          cursor: window.olderCursor,
          dir: Direction.older,
          limit: 50,
        );
        expect(back.items.last.pk, window.messages.first.pk - 1);
      },
    );

    test('pages on the centre side of the screen go only with a re-anchor '
        'on a message that shows: it becomes the first below the centre, '
        'and the shift is the one it came with', () async {
      final window = MessageWindow(cap: 100);
      window.replace(
        await core.messages(_chat, dir: Direction.older, limit: 50),
      );
      for (var i = 0; i < 2; i++) {
        window.addOlder(
          await core.messages(
            _chat,
            cursor: window.olderCursor,
            dir: Direction.older,
            limit: 50,
          ),
        );
      }
      // The oldest messages show: the newest page, between them and the
      // centre, has to go.
      final shown = window.messages.take(5).toList();
      final without = window.trim(
        firstVisible: shown.first.pk,
        lastVisible: shown.last.pk,
      );
      expect(without.dropped, 0, reason: 'no message to re-anchor on');
      expect(window.length, 150);

      final result = window.trim(
        firstVisible: shown.first.pk,
        lastVisible: shown.last.pk,
        anchor: (pk: shown[2].pk, shift: -321.5),
      );
      expect(result.reanchored, isTrue);
      expect(result.shift, -321.5);
      expect(result.dropped, 50);
      expect(window.length, 100);
      expect(_messages(window.layout.newer).first, shown[2].pk);
      expect(window.reachedNewest, isFalse);
      // Its cursor brings the dropped page back.
      final next = await core.messages(
        _chat,
        cursor: window.newerCursor,
        dir: Direction.newer,
        limit: 50,
      );
      expect(next.items.first.pk, window.messages.last.pk + 1);
    });

    test('the page just loaded is never the one that goes, even when what '
        'shows is nearer the other end: that end goes, or nothing (review '
        'of the macOS runs)', () async {
      Future<MessageWindow> loaded() async {
        final window = MessageWindow(cap: 100);
        window.replace(
          await core.messages(_chat, dir: Direction.older, limit: 50),
        );
        for (var i = 0; i < 2; i++) {
          window.addOlder(
            await core.messages(
              _chat,
              cursor: window.olderCursor,
              dir: Direction.older,
              limit: 50,
            ),
          );
        }
        return window;
      }

      // What shows is nearer the newest end (index 90 to 95 of 150): the
      // far end is the oldest, the page that just came.
      var window = await loaded();
      final oldest = window.oldest!.pk;
      final shown = window.messages.sublist(90, 96);
      var result = window.trim(
        firstVisible: shown.first.pk,
        lastVisible: shown.last.pk,
        keep: ThreadEnd.oldest,
      );
      expect(result.dropped, 0, reason: 'the newest end needs a re-anchor');
      expect(window.length, 150);
      expect(window.oldest!.pk, oldest);

      window = await loaded();
      result = window.trim(
        firstVisible: shown.first.pk,
        lastVisible: shown.last.pk,
        anchor: (pk: shown[2].pk, shift: 12),
        keep: ThreadEnd.oldest,
      );
      expect(result.reanchored, isTrue);
      expect(window.oldest!.pk, oldest);
      expect(window.length, lessThanOrEqualTo(100));

      // Without a side to keep, the far end goes, as before.
      window = await loaded();
      window.trim(firstVisible: shown.first.pk, lastVisible: shown.last.pk);
      expect(window.oldest!.pk, greaterThan(oldest));
    });

    test('a jump replaces the window, around its target', () async {
      final window = MessageWindow()
        ..replace(await core.messages(_chat, dir: Direction.older, limit: 50));
      final target = history[4000];
      window.replace(
        await core.messagesAround(_chat, _ref(target), radius: 25),
        anchorPk: target.pk,
      );
      expect(window.length, 51);
      expect(_messages(window.layout.newer).first, target.pk);
      expect(window.reachedNewest, isFalse);
      expect(window.reachedOldest, isFalse);
    });
  });
}
