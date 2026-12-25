// The chat list's state on a FakeCoreApi (spec M3-09): pages of 50 (R2),
// the filter (R5), the core's chat events (R6, R11), the keyboard's
// selection (R8) and the LRU of rows.
import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/inbox/data/inbox_repository.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/inbox/state/inbox_filter.dart';
import 'package:switchloft/features/inbox/state/inbox_sessions.dart';

import '../../support/inbox_queries.dart';

/// [count] chats of `default`, pk 1 to [count], each a second newer than
/// the one before: the newest is pk [count].
List<ChatRowDto> _chats(int count) => [
  for (var pk = 1; pk <= count; pk++) fakeChat(pk: pk, lastTs: 1000 + pk),
];

/// The list on [core], once its first page has come.
Future<ProviderContainer> _start(FakeCoreApi core) async {
  final container = ProviderContainer(
    overrides: [coreApiProvider.overrideWithValue(core)],
  );
  addTearDown(container.dispose);
  container.read(inboxControllerProvider);
  await pumpEventQueue();
  return container;
}

extension on ProviderContainer {
  InboxState get inbox => read(inboxControllerProvider);
  InboxController get list => read(inboxControllerProvider.notifier);
  List<int> get pks => [for (final entry in inbox.entries) entry.pk];
}

/// The row of [chats] with this pk, changed.
ChatRowDto _changed(
  List<ChatRowDto> chats,
  int pk, {
  required int lastTs,
  int unread = 0,
}) {
  final index = chats.indexWhere((row) => row.pk == pk);
  final row = fakeChat(pk: pk, lastTs: lastTs, unread: unread);
  if (index >= 0) chats[index] = row;
  return row;
}

UiEvent _told(ChatRowDto row) =>
    UiEvent.chatChanged(chat: row.chat, lastTs: row.lastTs, pk: row.pk);

void main() {
  // `want` reads after the frame: the binding schedules it.
  TestWidgetsFlutterBinding.ensureInitialized();

  group('pages (R2)', () {
    test(
      'the first page has 50 chats, newest first, from the first query',
      () async {
        final core = FakeCoreApi(chats: _chats(120));
        final container = await _start(core);
        expect(container.inbox.isLoading, isFalse);
        expect(container.inbox.entries, hasLength(inboxPageSize));
        expect(container.pks.first, 120);
        expect(container.pks.last, 71);
        expect(container.inbox.hasMore, isTrue);
        expect(core.inboxQueries.map(describeQuery), [
          describeQuery(const InboxFilter().query(limit: inboxPageSize)),
        ]);
        expect(container.inbox.row(fakeChat(pk: 120).chat)?.pk, 120);
      },
    );

    test('the next page goes on from the cursor, once at a time, until the '
        'last', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final container = await _start(core);
      final first = core.inboxQueries.single;
      await Future.wait([container.list.loadMore(), container.list.loadMore()]);
      expect(core.inboxQueries, hasLength(2), reason: 'one page at a time');
      expect(core.inboxQueries[1].cursor, isNotNull);
      expect(core.inboxQueries[1].limit, first.limit);
      expect(container.pks, [for (var pk = 120; pk > 20; pk--) pk]);
      await container.list.loadMore();
      expect(container.inbox.entries, hasLength(120));
      expect(container.inbox.hasMore, isFalse);
      await container.list.loadMore();
      expect(core.inboxQueries, hasLength(3), reason: 'none after the last');
    });

    test('a failed page says why, and retry starts again', () async {
      final core = FakeCoreApi(chats: _chats(3));
      final container = await _start(core);
      core.nextError = const BridgeError(
        code: ErrorCode.store,
        message: 'disk',
      );
      container.list.retry();
      await pumpEventQueue();
      expect(container.inbox.list.hasError, isTrue);
      expect(container.inbox.list.error, isA<BridgeError>());
      container.list.retry();
      await pumpEventQueue();
      expect(container.inbox.list.value, hasLength(3));
    });
  });

  test('a core that did not start is asked nothing: the list has its '
      'error, and the session chips none', () async {
    const startError = BridgeError(code: ErrorCode.store, message: 'disk');
    final core = FakeCoreApi(chats: _chats(3), sessions: [fakeSession()]);
    final container = ProviderContainer(
      overrides: [
        coreApiProvider.overrideWithValue(core),
        coreStartErrorProvider.overrideWithValue(startError),
      ],
    );
    addTearDown(container.dispose);
    container.read(inboxControllerProvider);
    await pumpEventQueue();
    expect(container.inbox.list.error, startError);
    container.list.retry();
    await pumpEventQueue();
    expect(container.inbox.list.error, startError);
    expect(container.read(inboxSessionsProvider), isEmpty);
    expect(core.inboxQueries, isEmpty);
    expect(core.chatRowsCalls, isEmpty);
  });

  test('mergeEntries places each entry by (lastTs, pk), both descending, '
      'without the chats that went', () {
    InboxEntry entry(int lastTs, int pk) => InboxEntry(
      ChatRef(serverId: 's', session: 'd', chatId: '$pk@c.us'),
      lastTs,
      pk,
    );
    final entries = [entry(10, 5), entry(10, 3), entry(8, 9), entry(5, 1)];
    List<(int, int)> keys(List<InboxEntry> list) => [
      for (final e in list) (e.lastTs, e.pk),
    ];
    final merged = mergeEntries(
      entries,
      {entry(8, 9).chat},
      [entry(1, 2), entry(10, 4), entry(11, 6), entry(10, 6), entry(9, 7)],
    );
    expect(keys(merged), [
      (11, 6),
      (10, 6),
      (10, 5),
      (10, 4),
      (10, 3),
      (9, 7),
      (5, 1),
      (1, 2),
    ]);
    expect(keys(mergeEntries(const [], const {}, [entry(1, 1)])), [(1, 1)]);
    expect(keys(mergeEntries(entries, const {}, const [])), keys(entries));
  });

  group('chat events (R6, R11)', () {
    test('a loaded chat that changed is read and moves to its place', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final chats = core.chats;
      final container = await _start(core);
      final moved = _changed(chats, 80, lastTs: 5000, unread: 3);
      core.push([_told(moved)]);
      await pumpEventQueue();
      expect(container.pks.first, 80);
      expect(container.pks.where((pk) => pk == 80), hasLength(1));
      expect(container.inbox.entries, hasLength(50));
      expect(container.inbox.row(moved.chat)?.unread, 3);
      expect(core.chatRowsCalls.single.chats, [moved.chat]);
      expect(
        core.chatRowsCalls.single.query.unreadOnly,
        isFalse,
        reason: "the list's own filter",
      );
    });

    test('a chat that lands within the loaded pages is read and placed, '
        'one that is new too', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final chats = core.chats;
      final container = await _start(core);
      final up = _changed(chats, 10, lastTs: 1100);
      final added = fakeChat(pk: 500, lastTs: 9000);
      chats.add(added);
      core.push([_told(up), _told(added)]);
      await pumpEventQueue();
      expect(container.pks.first, 500);
      expect(container.pks.indexOf(10), container.pks.indexOf(100) + 1);
      expect(container.inbox.entries, hasLength(52));
    });

    test('a chat that lands below the loaded pages while more follow is not '
        'read, and leaves the list', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final chats = core.chats;
      final container = await _start(core);
      final down = _changed(chats, 90, lastTs: 500);
      final elsewhere = _changed(chats, 3, lastTs: 600);
      core.push([_told(down), _told(elsewhere)]);
      await pumpEventQueue();
      expect(container.pks, isNot(contains(90)));
      expect(container.pks, isNot(contains(3)));
      expect(core.chatRowsCalls, isEmpty);
      // It comes with a later page, once.
      await container.list.loadMore();
      await container.list.loadMore();
      expect(container.pks.where((pk) => pk == 90), hasLength(1));
      expect(container.pks.last, 90);
    });

    test(
      'with every page loaded, a chat is read and placed anywhere',
      () async {
        final core = FakeCoreApi(chats: _chats(10));
        final chats = core.chats;
        final container = await _start(core);
        expect(container.inbox.hasMore, isFalse);
        final down = _changed(chats, 9, lastTs: 1);
        core.push([_told(down)]);
        await pumpEventQueue();
        expect(container.pks.last, 9);
        expect(container.pks, hasLength(10));
      },
    );

    test(
      'a chat its read leaves out has left the filter, and the list',
      () async {
        final core = FakeCoreApi(
          chats: _chats(5)..[2] = fakeChat(pk: 3, lastTs: 1003, unread: 1),
        );
        final chats = core.chats;
        final container = await _start(core);
        container.list.setView(InboxView.unread);
        await pumpEventQueue();
        expect(container.pks, [3]);
        final read = _changed(chats, 3, lastTs: 1003);
        core.push([_told(read)]);
        await pumpEventQueue();
        expect(container.pks, isEmpty);
      },
    );

    test('a removed chat leaves the list; when it was open, its survivor '
        'opens and is selected', () async {
      final core = FakeCoreApi(chats: _chats(5));
      final chats = core.chats;
      final container = await _start(core);
      final lid = chats[1].chat;
      final phone = chats[3].chat;
      container.list.open(lid);
      chats.removeAt(1);
      core.push([UiEvent.chatRemoved(chat: lid, mergedInto: phone)]);
      await pumpEventQueue();
      expect(container.pks, [5, 4, 3, 1]);
      expect(container.inbox.open, phone);
      expect(container.inbox.selected, phone);

      container.list.open(chats.first.chat);
      core.push([UiEvent.chatRemoved(chat: chats.first.chat)]);
      await pumpEventQueue();
      expect(container.inbox.open, isNull, reason: 'gone, with no survivor');
    });

    test('the chats of a removed session leave the list', () async {
      final core = FakeCoreApi(
        chats: [
          ..._chats(3),
          fakeChat(pk: 10, lastTs: 50, session: 'home'),
          fakeChat(pk: 11, lastTs: 60, serverId: 'server-2', session: 'home'),
        ],
      );
      final container = await _start(core);
      expect(container.pks, hasLength(5));
      core.push([
        const UiEvent.sessionRemoved(
          SessionRef(serverId: 'server-1', name: 'home'),
        ),
      ]);
      await pumpEventQueue();
      expect(container.pks, [3, 2, 1, 11]);
    });

    test(
      'events that come while the first page loads are applied after it',
      () async {
        final core = FakeCoreApi(chats: _chats(3))..holdInbox = Completer();
        final chats = core.chats;
        final container = ProviderContainer(
          overrides: [coreApiProvider.overrideWithValue(core)],
        );
        addTearDown(container.dispose);
        container.read(inboxControllerProvider);
        await pumpEventQueue();
        // The page was read before these changes: it doesn't have them.
        final added = fakeChat(pk: 9, lastTs: 9000);
        final gone = chats.removeAt(0);
        chats.add(added);
        core.push([_told(added), UiEvent.chatRemoved(chat: gone.chat)]);
        core.holdInbox!.complete();
        await pumpEventQueue();
        expect(container.pks, [9, 3, 2]);
      },
    );
  });

  group("a removed session's chats stay gone (review M1)", () {
    const work = SessionRef(serverId: 'server-1', name: 'work');

    /// Three chats of `default`, and [x], of `work`, the newest.
    FakeCoreApi core(ChatRowDto x) => FakeCoreApi(chats: [..._chats(3), x]);

    test('a change and the removal of its session in one batch', () async {
      final x = fakeChat(pk: 9, lastTs: 5000, session: 'work');
      final fake = core(x);
      final container = await _start(fake);
      expect(container.pks, [9, 3, 2, 1]);
      // A resync deletes only the session's row: its chats stay listed.
      final moved = fakeChat(pk: 9, lastTs: 6000, session: 'work');
      fake.chats[3] = moved;
      fake.push([_told(moved), const UiEvent.sessionRemoved(work)]);
      await pumpEventQueue();
      expect(container.pks, [3, 2, 1]);
    });

    test('a read already on its way when the session goes', () async {
      final x = fakeChat(pk: 9, lastTs: 5000, session: 'work');
      final fake = core(x);
      final container = await _start(fake);
      final moved = fakeChat(pk: 9, lastTs: 6000, session: 'work');
      fake
        ..chats[3] = moved
        ..holdChatRows = Completer();
      final held = fake.holdChatRows!;
      fake.push([_told(moved)]);
      await pumpEventQueue();
      expect(fake.chatRowsCalls, hasLength(1), reason: 'the read is out');
      fake.push([const UiEvent.sessionRemoved(work)]);
      held.complete();
      await pumpEventQueue();
      expect(container.pks, [3, 2, 1]);
    });

    test('a page after the removal leaves its chats out, and the session '
        'back lists them again', () async {
      final chats = [
        for (var pk = 1; pk <= 60; pk++)
          fakeChat(
            pk: pk,
            lastTs: 1000 + pk,
            session: pk.isEven ? 'work' : 'default',
          ),
      ];
      final fake = FakeCoreApi(chats: chats);
      final container = await _start(fake);
      fake.push([const UiEvent.sessionRemoved(work)]);
      await pumpEventQueue();
      await container.list.loadMore();
      expect(container.pks, [for (var pk = 59; pk > 0; pk -= 2) pk]);

      fake.push([UiEvent.sessionUpsert(fakeSession(name: 'work'))]);
      await pumpEventQueue();
      await container.list.loadMore();
      expect(container.pks, hasLength(60));
      final x = fake.chats.firstWhere((row) => row.pk == 2);
      final moved = fakeChat(pk: 2, lastTs: 9000, session: 'work');
      fake.chats[fake.chats.indexOf(x)] = moved;
      fake.push([_told(moved)]);
      await pumpEventQueue();
      expect(container.pks.first, 2, reason: 'its changes count again');
    });
  });

  group('a read that something newer overtook (mutation D9)', () {
    test('a chat removed while its read was out stays gone', () async {
      final fake = FakeCoreApi(chats: _chats(3));
      final container = await _start(fake);
      final x = fake.chats[0];
      final moved = fakeChat(pk: x.pk, lastTs: 9000);
      fake
        ..chats[0] = moved
        ..holdChatRows = Completer();
      final held = fake.holdChatRows!;
      fake.push([_told(moved)]);
      await pumpEventQueue();
      fake.push([UiEvent.chatRemoved(chat: x.chat)]);
      await pumpEventQueue();
      expect(container.pks, [3, 2]);
      held.complete();
      await pumpEventQueue();
      expect(container.pks, [3, 2], reason: "the held read had X's row");
    });

    test('of two changes in a row, the newest row wins when the first read '
        'answers last', () async {
      final fake = FakeCoreApi(chats: _chats(3));
      final container = await _start(fake);
      final older = fakeChat(pk: 1, lastTs: 9000, unread: 1);
      fake
        ..chats[0] = older
        ..holdChatRows = Completer();
      final held = fake.holdChatRows!;
      fake.push([_told(older)]);
      await pumpEventQueue();
      final newer = fakeChat(pk: 1, lastTs: 9100, unread: 2);
      fake.chats[0] = newer;
      fake.push([_told(newer)]);
      await pumpEventQueue();
      expect(container.inbox.row(newer.chat)?.unread, 2);
      held.complete();
      await pumpEventQueue();
      expect(container.inbox.row(newer.chat)?.unread, 2);
      expect(container.inbox.entries.first, InboxEntry.of(newer));
    });
  });

  test('a loaded chat that a later page brings again is listed once '
      '(mutation D12)', () async {
    final fake = FakeCoreApi(chats: _chats(120));
    final container = await _start(fake);
    expect(container.pks, contains(100));
    // Its stored row moved below the loaded pages; its event hasn't come.
    _changed(fake.chats, 100, lastTs: 500);
    await container.list.loadMore();
    await container.list.loadMore();
    expect(container.inbox.hasMore, isFalse);
    expect(container.pks.where((pk) => pk == 100), hasLength(1));
    expect(container.inbox.entries, hasLength(120));
  });

  group('a page on its way (PR #240 review, Medium)', () {
    test(
      'its old row of a chat that changed meanwhile is not cached',
      () async {
        final fake = FakeCoreApi(chats: _chats(120));
        final container = await _start(fake);
        // pk 60 is on page 2.
        final page = fake.holdInbox = Completer();
        final loading = container.list.loadMore();
        fake.holdInbox = null;
        final moved = _changed(fake.chats, 60, lastTs: 9000, unread: 5);
        fake.push([_told(moved)]);
        await pumpEventQueue();
        expect(container.pks.first, 60);
        page.complete();
        await loading;
        expect(
          container.inbox.row(moved.chat)?.unread,
          5,
          reason: 'the new row',
        );
        expect(container.inbox.row(moved.chat)?.lastTs, 9000);
        expect(container.pks.where((pk) => pk == 60), hasLength(1));
        expect(container.pks.first, 60);
      },
    );

    test('a chat removed meanwhile does not come back with the page', () async {
      final fake = FakeCoreApi(chats: _chats(120));
      final container = await _start(fake);
      // pk 60 is on page 2, which is read before it goes.
      final page = fake.holdInbox = Completer();
      final loading = container.list.loadMore();
      fake.holdInbox = null;
      final gone = fake.chats.firstWhere((row) => row.pk == 60);
      fake.chats.remove(gone);
      fake.push([UiEvent.chatRemoved(chat: gone.chat)]);
      await pumpEventQueue();
      page.complete();
      await loading;
      expect(container.pks, isNot(contains(60)));
      expect(container.inbox.peek(gone.chat), isNull);
      expect(container.inbox.entries, hasLength(99));
    });

    test('a chat that moved below the loaded range meanwhile is placed once '
        'the page has come', () async {
      final fake = FakeCoreApi(chats: _chats(120));
      final container = await _start(fake);
      final page = fake.holdInbox = Completer();
      final loading = container.list.loadMore();
      fake.holdInbox = null;
      // Loaded pk 100 moves into page 2's range, which was read before.
      final moved = _changed(fake.chats, 100, lastTs: 1050);
      fake.push([_told(moved)]);
      await pumpEventQueue();
      expect(container.pks, isNot(contains(100)), reason: 'below for now');
      page.complete();
      await loading;
      await pumpEventQueue();
      expect(container.pks.where((pk) => pk == 100), hasLength(1));
      expect(container.pks.indexOf(100), container.pks.indexOf(50) - 1);
      expect(container.inbox.entries, hasLength(100));
    });
  });

  test('a batch of 200 reads places every chat where it goes (PR #240 '
      'review, Low)', () async {
    // An empty list with no page to come, as before a first sync: every
    // chat told is read and placed.
    final fake = FakeCoreApi(chats: _chats(10));
    final container = await _start(fake);
    expect(container.inbox.hasMore, isFalse);
    final told = <UiEvent>[];
    for (var n = 0; n < 200; n++) {
      // Times that interleave with the loaded chats and each other, with
      // ties in a second.
      final row = fakeChat(pk: 1000 + n, lastTs: 995 + (n * 7) % 30);
      fake.chats.add(row);
      told.add(_told(row));
    }
    // Two loaded chats move too, one up and one down.
    told
      ..add(_told(_changed(fake.chats, 3, lastTs: 2000)))
      ..add(_told(_changed(fake.chats, 9, lastTs: 990)));
    fake.push(told);
    await pumpEventQueue();
    expect(fake.chatRowsCalls.map((call) => call.chats.length), [200, 2]);
    final expected = [...fake.chats]
      ..sort(
        (a, b) => b.lastTs != a.lastTs
            ? b.lastTs.compareTo(a.lastTs)
            : b.pk.compareTo(a.pk),
      );
    expect(container.pks, [for (final row in expected) row.pk]);
  });

  test('no read token is kept for a chat with nothing in flight (PR #240 '
      'review, Low)', () async {
    final fake = FakeCoreApi(chats: _chats(120));
    final container = await _start(fake);
    // Removed chats, chats that land below, and chats read and placed.
    fake.push([
      for (var pk = 111; pk <= 120; pk++)
        UiEvent.chatRemoved(chat: fakeChat(pk: pk).chat),
      for (var pk = 101; pk <= 110; pk++)
        _told(_changed(fake.chats, pk, lastTs: 1)),
      for (var pk = 91; pk <= 100; pk++)
        _told(_changed(fake.chats, pk, lastTs: 5000 + pk)),
    ]);
    await pumpEventQueue();
    expect(container.pks.take(10), [for (var pk = 100; pk > 90; pk--) pk]);
    expect(container.list.trackedReads, 0);

    // One read held: its token stays while it is out.
    final held = fake.holdChatRows = Completer();
    fake.push([_told(_changed(fake.chats, 80, lastTs: 9000))]);
    await pumpEventQueue();
    fake.push([UiEvent.chatRemoved(chat: fakeChat(pk: 80).chat)]);
    await pumpEventQueue();
    expect(container.list.trackedReads, 1);
    held.complete();
    await pumpEventQueue();
    expect(container.pks, isNot(contains(80)));
    expect(container.list.trackedReads, 0);
  });

  group('a read that fails (PR #240 review, missing test)', () {
    test('keeps the row as it was', () async {
      final fake = FakeCoreApi(chats: _chats(3));
      final container = await _start(fake);
      final before = container.inbox.row(fakeChat(pk: 2).chat);
      _changed(fake.chats, 2, lastTs: 9000, unread: 4);
      fake.nextError = const BridgeError(
        code: ErrorCode.store,
        message: 'busy',
      );
      fake.push([_told(fake.chats[1])]);
      await pumpEventQueue();
      expect(container.pks, [3, 2, 1], reason: 'not removed, not moved');
      expect(container.inbox.row(fakeChat(pk: 2).chat), before);
      expect(container.list.trackedReads, 0);
    });

    test('a row without its DTO asks again when it shows again', () async {
      final fake = FakeCoreApi(chats: _chats(3));
      final container = await _start(fake);
      final chat = fakeChat(pk: 2).chat;
      container.inbox.cache.remove(chat);
      fake.nextError = const BridgeError(
        code: ErrorCode.store,
        message: 'busy',
      );
      container.list.want(chat);
      await container.list.fetchWanted();
      expect(container.inbox.row(chat), isNull);
      expect(container.pks, [3, 2, 1], reason: 'still listed');
      container.list.want(chat);
      await container.list.fetchWanted();
      expect(container.inbox.row(chat)?.pk, 2);
      expect(fake.chatRowsCalls.single.chats, [chat]);
    });
  });

  group('the filter (R5)', () {
    test('a change lists again from the first page', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final container = await _start(core);
      await container.list.loadMore();
      container.list.setView(InboxView.groups);
      await pumpEventQueue();
      expect(
        describeQuery(core.inboxQueries.last),
        describeQuery(
          const InboxFilter(view: InboxView.groups).query(limit: inboxPageSize),
        ),
      );
      expect(container.inbox.filter.view, InboxView.groups);
      expect(container.inbox.entries, isEmpty);
    });

    test('keeps the open and selected chat when the new filter lists it, '
        'and drops it when not', () async {
      final core = FakeCoreApi(
        chats: [
          fakeChat(pk: 1, lastTs: 10, unread: 2),
          fakeChat(pk: 2, lastTs: 20),
        ],
      );
      final chats = core.chats;
      final container = await _start(core);
      container.list.open(chats[0].chat);
      container.list.setView(InboxView.unread);
      await pumpEventQueue();
      expect(container.inbox.open, chats[0].chat);
      expect(container.inbox.selected, chats[0].chat);
      container.list.setView(InboxView.groups);
      await pumpEventQueue();
      expect(container.inbox.open, isNull);
      expect(container.inbox.selected, isNull);
    });

    test('keeps the open chat when it is in the result beyond the first '
        'page', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final chats = core.chats;
      final container = await _start(core);
      container.list.open(chats[5].chat);
      container.list.toggleSession(
        const SessionRef(serverId: 'server-1', name: 'default'),
      );
      await pumpEventQueue();
      expect(container.inbox.open, chats[5].chat);
    });

    test('a failed read of the open chat beyond the first page drops only '
        'that chat: the page still lists (PR #240 review, Low)', () async {
      final core = FakeCoreApi(chats: _chats(120));
      final chats = core.chats;
      final container = await _start(core);
      container.list.open(chats[5].chat);
      final page = core.holdInbox = Completer();
      container.list.toggleSession(
        const SessionRef(serverId: 'server-1', name: 'default'),
      );
      await pumpEventQueue();
      // The page was asked for; the read of the open chat comes next.
      core
        ..holdInbox = null
        ..nextError = const BridgeError(code: ErrorCode.store, message: 'disk');
      page.complete();
      await pumpEventQueue();
      expect(container.inbox.list.hasError, isFalse);
      expect(container.inbox.entries, hasLength(inboxPageSize));
      expect(container.inbox.open, isNull);
      expect(container.inbox.selected, isNull);
    });
  });

  group('the selection (R8)', () {
    test('focus selects the first chat; down and up move within the list, '
        'and open opens the selected one', () async {
      final container = await _start(FakeCoreApi(chats: _chats(4)));
      container.list.focusList();
      expect(container.inbox.selected, fakeChat(pk: 4).chat);
      container.list
        ..moveSelection(1)
        ..moveSelection(1);
      expect(container.inbox.selected, fakeChat(pk: 2).chat);
      expect(container.inbox.open, isNull);
      container.list.openSelected();
      expect(container.inbox.open, fakeChat(pk: 2).chat);
      container.list
        ..moveSelection(10)
        ..moveSelection(1);
      expect(container.inbox.selected, fakeChat(pk: 1).chat, reason: 'end');
      container.list.moveSelection(-10);
      expect(container.inbox.selected, fakeChat(pk: 4).chat, reason: 'start');
    });

    test('focus keeps a selection, or selects the open chat', () async {
      final container = await _start(FakeCoreApi(chats: _chats(4)));
      container.list.open(fakeChat(pk: 2).chat);
      container.list.focusList();
      expect(container.inbox.selected, fakeChat(pk: 2).chat);
    });
  });

  group('rows that left the LRU', () {
    test('are read again when they show, at most 200 a call, and a chat '
        'that is gone leaves the list', () async {
      final core = FakeCoreApi(chats: _chats(600));
      final chats = core.chats;
      final container = await _start(core);
      for (var page = 1; page < 12; page++) {
        await container.list.loadMore();
      }
      expect(container.inbox.entries, hasLength(600));
      final top = container.inbox.entries.take(100).map((e) => e.chat).toList();
      expect(container.inbox.row(top.first), isNull, reason: 'out of the LRU');
      final gone = chats.removeAt(chats.length - 2);
      for (final chat in top) {
        container.list.want(chat);
      }
      for (final entry in container.inbox.entries.skip(100).take(150)) {
        container.inbox.cache.remove(entry.chat);
        container.list.want(entry.chat);
      }
      await container.list.fetchWanted();
      expect(core.chatRowsCalls.map((call) => call.chats.length), [200, 50]);
      expect(container.inbox.row(top.first)?.pk, 600);
      expect(container.pks, isNot(contains(gone.pk)));
      expect(container.inbox.entries, hasLength(599));
    });
  });

  test('a session logged in as another account has other chats: the list '
      'is read again (spec M1-15b, R2)', () async {
    SessionDto session(String me) => SessionDto(
      serverId: 'server-1',
      name: 'default',
      status: const SessionStatusDto.working(),
      statusData: const StatusDataDto.none(),
      meId: me,
      color: 0,
      unreadChats: 0,
      unreadMessages: 0,
      unreadMentions: 0,
    );
    final core = FakeCoreApi(
      chats: _chats(3),
      sessions: [session('15550001111@c.us')],
    );
    await _start(core);
    expect(core.inboxQueries, hasLength(1));
    core.push([UiEvent.sessionUpsert(session('15550001111@c.us'))]);
    await pumpEventQueue();
    expect(core.inboxQueries, hasLength(1), reason: 'the same account');
    core.push([UiEvent.sessionUpsert(session('15550002222@c.us'))]);
    await pumpEventQueue();
    expect(core.inboxQueries, hasLength(2));
    expect(core.inboxQueries.last.cursor, isNull);
  });

  group('the session chips (R5)', () {
    test('list every session, and follow the session events', () async {
      final core = FakeCoreApi(
        sessions: [
          fakeSession(),
          fakeSession(name: 'home', color: 2),
        ],
      );
      final container = ProviderContainer(
        overrides: [coreApiProvider.overrideWithValue(core)],
      );
      addTearDown(container.dispose);
      container.read(inboxSessionsProvider);
      await pumpEventQueue();
      List<String> names() => [
        for (final session in container.read(inboxSessionsProvider))
          session.name,
      ];
      expect(names(), ['default', 'home']);
      core.push([
        UiEvent.sessionUpsert(fakeSession(name: 'shop', color: 4)),
        const UiEvent.sessionRemoved(
          SessionRef(serverId: 'server-1', name: 'default'),
        ),
        UiEvent.sessionUpsert(fakeSession(name: 'home', color: 5)),
      ]);
      expect(names(), ['home', 'shop']);
      expect(container.read(inboxSessionsProvider).first.color, 5);
    });
  });
}
