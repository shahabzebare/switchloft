// A chat's thread on a FakeCoreApi (spec M3-10): the newest page, paging
// both ways (R2), jumps (R4, R5), the core's MessagesChanged (R8, R10),
// new messages and their count (R6), and the cap (R9).
import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';
import 'package:switchloft/features/thread/data/thread_repository.dart';
import 'package:switchloft/features/thread/state/message_window.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

final _end = DateTime(2026, 12, 20, 18);

/// The thread of [_chat] on [core], once its first page has come.
Future<ProviderContainer> _start(
  FakeCoreApi core, {
  int cap = kMessageWindowCap,
  ThreadRepository? repository,
}) async {
  final container = ProviderContainer(
    overrides: [
      coreApiProvider.overrideWithValue(core),
      threadWindowCapProvider.overrideWithValue(cap),
      if (repository != null)
        threadRepositoryProvider.overrideWithValue(repository),
    ],
  );
  addTearDown(container.dispose);
  container.listen(threadControllerProvider(_chat), (_, _) {});
  await pumpEventQueue();
  return container;
}

extension on ProviderContainer {
  ThreadState get thread => read(threadControllerProvider(_chat));
  ThreadController get controller =>
      read(threadControllerProvider(_chat).notifier);
  List<int> get pks => [for (final m in thread.window.messages) m.pk];
}

/// The core's thread calls, with jumps that fail with something that is
/// not a [BridgeError].
class _BrokenJumps extends ThreadRepository {
  const _BrokenJumps(super.core);

  @override
  Future<MsgRef?> atOrAfter(ChatRef chat, DateTime day) =>
      Future.error(StateError('the bridge went away'));

  @override
  Future<MessagePage> around(
    ChatRef chat,
    MsgRef msg, {
    int radius = kQuoteRadius,
  }) => Future.error(StateError('the bridge went away'));
}

/// The core's thread calls, with the calls that page newer messages in
/// failing once when asked to.
class _FlakyNewer extends ThreadRepository {
  _FlakyNewer(super.core);

  /// Whether the next `around` fails.
  bool failAround = false;

  /// Whether the next `newer` fails.
  bool failNewer = false;

  @override
  Future<MessagePage> around(
    ChatRef chat,
    MsgRef msg, {
    int radius = kQuoteRadius,
  }) {
    if (failAround) {
      failAround = false;
      return Future.error(StateError('the bridge went away'));
    }
    return super.around(chat, msg, radius: radius);
  }

  @override
  Future<MessagePage> newer(ChatRef chat, Cursor cursor) {
    if (failNewer) {
      failNewer = false;
      return Future.error(StateError('the bridge went away'));
    }
    return super.newer(chat, cursor);
  }
}

/// Whether [messages] are in the chat's order, by time and then row id,
/// each once.
bool _inOrder(List<MessageDto> messages) {
  for (var i = 1; i < messages.length; i++) {
    final (a, b) = (messages[i - 1], messages[i]);
    if (a.ts > b.ts || (a.ts == b.ts && a.pk >= b.pk)) return false;
  }
  return true;
}

/// A message after the history's newest, as the core would store it.
MessageDto _newMessage(List<MessageDto> history, {String body = 'new'}) =>
    fakeMessage(
      pk: history.last.pk + 1,
      ts: history.last.ts + 60,
      body: body,
      chatId: _chat.chatId,
    );

MsgRef _ref(MessageDto message) => MsgRef(
  serverId: _chat.serverId,
  session: _chat.session,
  msgId: message.msgId,
);

void main() {
  late List<MessageDto> history;
  late FakeCoreApi core;

  setUp(() {
    history = fakeHistory(_chat, count: 400, end: _end);
    core = FakeCoreApi(history: {_chat: history});
  });

  group('pages (R2)', () {
    test('opens with the newest page: messages(chat, null, Older, 50), at '
        'the bottom', () async {
      final container = await _start(core);
      expect(core.messagesCalls.single.cursor, isNull);
      expect(core.messagesCalls.single.dir, Direction.older);
      expect(core.messagesCalls.single.limit, kThreadPageSize);
      expect(container.thread.status, const AsyncData<void>(null));
      expect(container.pks, [for (var pk = 351; pk <= 400; pk++) pk]);
      expect(container.thread.live, isTrue);
      expect(container.thread.placement, ThreadPlacement.bottom);
      expect(container.thread.generation, 1);
    });

    test(
      'a first page that fails is the error, and a retry loads it',
      () async {
        core.nextError = const BridgeError(code: ErrorCode.store, message: 'x');
        final container = await _start(core);
        expect(container.thread.status, isA<AsyncError<void>>());
        container.controller.retry();
        await pumpEventQueue();
        expect(container.thread.status, const AsyncData<void>(null));
        expect(container.thread.window.length, kThreadPageSize);
      },
    );

    test('loadOlder adds the page before, from the older cursor, once at a '
        'time', () async {
      final container = await _start(core);
      final cursor = container.thread.window.olderCursor;
      final layout = container.thread.layout;
      unawaited(container.controller.loadOlder());
      expect(container.thread.loadingOlder, isTrue);
      await container.controller.loadOlder();
      await pumpEventQueue();
      expect(core.messagesCalls, hasLength(2));
      expect(core.messagesCalls.last.cursor, cursor);
      expect(container.pks.first, 301);
      expect(container.thread.loadingOlder, isFalse);
      expect(
        container.thread.layout.older.sublist(0, layout.older.length),
        layout.older,
        reason: 'the loaded entries keep their indices',
      );
    });

    test('loadNewer pages newer after a jump, until the newest', () async {
      final container = await _start(core);
      final result = await container.controller.jumpToMessage(
        _ref(history[300]),
      );
      expect(result, JumpResult.jumped);
      expect(container.thread.live, isFalse);
      while (!container.thread.live) {
        await container.controller.loadNewer();
      }
      expect(container.pks.last, 400);
      expect(core.messagesCalls.last.dir, Direction.newer);
    });
  });

  group('jumps (R4, R5)', () {
    test('a jump to a date asks for the first message from local midnight, '
        'loads 25 on each side of it, and highlights it', () async {
      final container = await _start(core);
      final target = history[120];
      final time = DateTime.fromMillisecondsSinceEpoch(target.ts * 1000);
      final day = DateTime(time.year, time.month, time.day, 15);
      final midnight = DateTime(time.year, time.month, time.day);
      final first = history.firstWhere(
        (m) => m.ts >= midnight.millisecondsSinceEpoch ~/ 1000,
      );
      final hold = core.holdMessageAtOrAfter = Completer<void>();
      final jump = container.controller.jumpToDate(day);
      await pumpEventQueue();
      expect(container.thread.jumping, isTrue, reason: 'R4: the progress');
      core.holdMessageAtOrAfter = null;
      hold.complete();
      expect(await jump, JumpResult.jumped);
      expect(
        core.messageAtOrAfterCalls.single.ts,
        midnight.millisecondsSinceEpoch ~/ 1000,
      );
      expect(core.messagesAroundCalls.single.radius, kQuoteRadius);
      expect(core.messagesAroundCalls.single.msg.msgId, first.msgId);
      expect(container.thread.jumping, isFalse);
      expect(container.thread.highlighted, first.pk);
      expect(container.thread.placement, ThreadPlacement.jump);
      expect(container.thread.generation, 2);
      expect(container.thread.layout.newer.first, first.pk);
    });

    test('a date after the newest message jumps nowhere', () async {
      final container = await _start(core);
      final result = await container.controller.jumpToDate(
        _end.add(const Duration(days: 3)),
      );
      expect(result, JumpResult.noneThatNew);
      expect(container.thread.generation, 1);
      expect(container.thread.jumping, isFalse);
    });

    test('a quote of a message that is not stored is NotCached: nothing '
        'moves', () async {
      final container = await _start(core);
      final result = await container.controller.jumpToMessage(
        const MsgRef(serverId: 'server-1', session: 'default', msgId: 'gone'),
      );
      expect(result, JumpResult.notCached);
      expect(container.thread.generation, 1);
      expect(container.pks.last, 400);
    });

    test('showLatest goes back to the newest page, at the bottom', () async {
      final container = await _start(core);
      await container.controller.jumpToMessage(_ref(history[10]));
      await container.controller.showLatest();
      expect(container.thread.live, isTrue);
      expect(container.thread.placement, ThreadPlacement.bottom);
      expect(container.pks.last, 400);
      expect(container.thread.generation, 3);
    });
  });

  group("the core's MessagesChanged (R8, R10)", () {
    test('a changed message that shows is read with messageRows and '
        'replaced in place: the layout stays', () async {
      final container = await _start(core);
      final layout = container.thread.layout;
      final edited = fakeMessage(
        pk: 390,
        ts: history[389].ts,
        body: 'edited',
        chatId: _chat.chatId,
      );
      core.history[_chat]![389] = edited;
      core.push([
        fakeMessagesChanged(_chat, [390]),
      ]);
      await pumpEventQueue();
      expect(core.messageRowsCalls.single.pks, [390]);
      expect(container.thread.window.message(390)?.body, 'edited');
      expect(container.thread.layout, same(layout));
    });

    test('another chat\'s changes are not read', () async {
      await _start(core);
      core.push([
        fakeMessagesChanged(
          const ChatRef(
            serverId: 'server-1',
            session: 'default',
            chatId: '15550000002@c.us',
          ),
          [1],
        ),
      ]);
      await pumpEventQueue();
      expect(core.messageRowsCalls, isEmpty);
    });

    test(
      'a new message goes at the bottom while the newest page is loaded',
      () async {
        final container = await _start(core);
        final message = _newMessage(history);
        core.history[_chat]!.add(message);
        core.push([
          fakeMessagesChanged(_chat, [message.pk]),
        ]);
        await pumpEventQueue();
        expect(container.pks.last, message.pk);
        expect(container.thread.layout.newer.last, message.pk);
        expect(container.thread.liveVersion, 1);
        expect(container.thread.newCount, 0, reason: 'at the bottom');
      },
    );

    test('new messages while the user reads older ones count for the '
        'button (R6), until the bottom shows', () async {
      final container = await _start(core);
      final shown = history[360].pk;
      container.controller.viewportChanged(
        ThreadViewport(
          firstVisible: shown,
          lastVisible: shown + 5,
          atBottom: false,
        ),
      );
      for (var i = 0; i < 5; i++) {
        final message = _newMessage(core.history[_chat]!);
        core.history[_chat]!.add(message);
        core.push([
          fakeMessagesChanged(_chat, [message.pk]),
        ]);
        await pumpEventQueue();
      }
      expect(container.thread.newCount, 5);
      container.controller.viewportChanged(
        const ThreadViewport(
          firstVisible: 400,
          lastVisible: 405,
          atBottom: true,
        ),
      );
      expect(container.thread.newCount, 0);
    });

    test('an empty list reads every loaded message again, 200 a call, and '
        'looks for newer ones', () async {
      final container = await _start(core);
      for (var i = 0; i < 4; i++) {
        await container.controller.loadOlder();
      }
      expect(container.thread.window.length, 250);
      final message = _newMessage(history);
      core.history[_chat]!.add(message);
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      final read = [for (final call in core.messageRowsCalls) ...call.pks];
      expect(read.toSet(), {for (var pk = 151; pk <= 400; pk++) pk});
      expect(
        core.messageRowsCalls.every((call) => call.pks.length <= 200),
        isTrue,
      );
      expect(container.pks.last, message.pk);
    });

    test('a message told of that is stored inside the shown range, as by a '
        'gap-fill, is read and goes where it sorts (review L1)', () async {
      final container = await _start(core);
      final late = fakeMessage(
        pk: 5000,
        ts: history[369].ts,
        body: 'late',
        chatId: _chat.chatId,
      );
      core.history[_chat]!.insert(370, late);
      core.push([
        fakeMessagesChanged(_chat, [5000]),
      ]);
      await pumpEventQueue();
      final at = container.pks.indexOf(5000);
      expect(at, isNonNegative);
      expect(container.pks[at - 1], 370);
      expect(container.pks[at + 1], 371);
    });

    test('an empty list pages the shown range again from its cursor: a '
        'message stored inside it, which nobody told, goes where it sorts '
        '(review L1)', () async {
      final container = await _start(core);
      await container.controller.loadOlder();
      final cursor = container.thread.window.olderCursor;
      // A merge filed another chat's message into this one.
      final merged = fakeMessage(
        pk: 5001,
        ts: history[319].ts,
        body: 'merged',
        chatId: _chat.chatId,
      );
      core.history[_chat]!.insert(320, merged);
      core.messagesCalls.clear();
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      expect(
        core.messagesCalls.any(
          (call) => call.dir == Direction.newer && call.cursor == cursor,
        ),
        isTrue,
      );
      final at = container.pks.indexOf(5001);
      expect(at, isNonNegative);
      expect(container.pks[at - 1], 320);
      expect(container.pks[at + 1], 321);
    });

    test('a newer answer wins over an older one', () async {
      final container = await _start(core);
      core.history[_chat]![389] = fakeMessage(
        pk: 390,
        ts: history[389].ts,
        body: 'first',
        chatId: _chat.chatId,
      );
      final hold = core.holdMessageRows = Completer<void>();
      core.push([
        fakeMessagesChanged(_chat, [390]),
      ]);
      await pumpEventQueue();
      core.history[_chat]![389] = fakeMessage(
        pk: 390,
        ts: history[389].ts,
        body: 'second',
        chatId: _chat.chatId,
      );
      core.push([
        fakeMessagesChanged(_chat, [390]),
      ]);
      await pumpEventQueue();
      expect(container.thread.window.message(390)?.body, 'second');
      hold.complete();
      await pumpEventQueue();
      expect(container.thread.window.message(390)?.body, 'second');
    });

    test('changes that come while the first page is on its way are read '
        'after it', () async {
      final hold = core.holdMessages = Completer<void>();
      final container = ProviderContainer(
        overrides: [coreApiProvider.overrideWithValue(core)],
      );
      addTearDown(container.dispose);
      container.listen(threadControllerProvider(_chat), (_, _) {});
      await pumpEventQueue();
      core.history[_chat]![399] = fakeMessage(
        pk: 400,
        ts: history[399].ts,
        body: 'patched',
        chatId: _chat.chatId,
      );
      core.push([
        fakeMessagesChanged(_chat, [400]),
      ]);
      await pumpEventQueue();
      core.holdMessages = null;
      hold.complete();
      await pumpEventQueue();
      expect(container.thread.window.message(400)?.body, 'patched');
    });
  });

  group('races (PR #243 review)', () {
    test('new messages found after an empty list, while a told one went at '
        'the bottom meanwhile, keep the chat\'s order, each once', () async {
      final container = await _start(core);
      // Two new messages are stored; only an empty list tells of them.
      final n1 = _newMessage(core.history[_chat]!, body: 'n1');
      core.history[_chat]!.add(n1);
      final n2 = _newMessage(core.history[_chat]!, body: 'n2');
      core.history[_chat]!.add(n2);
      final hold = core.holdMessages = Completer<void>();
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      // The page after the newest, [n1, n2], is held. n2 is told of and
      // read meanwhile: it goes at the bottom.
      core.push([
        fakeMessagesChanged(_chat, [n2.pk]),
      ]);
      await pumpEventQueue();
      expect(
        container.thread.window.contains(n2.pk),
        isFalse,
        reason: 'it waits for its page, after n1',
      );
      core.holdMessages = null;
      hold.complete();
      await pumpEventQueue();
      final messages = container.thread.window.messages;
      expect(_inOrder(messages), isTrue, reason: '${container.pks.skip(45)}');
      expect(container.pks.sublist(container.pks.length - 3), [
        400,
        n1.pk,
        n2.pk,
      ]);
      // The slivers show them in the same order: the centre sliver from its
      // far end, then the one below it.
      final layout = container.thread.layout;
      final shown = [
        for (final key in [...layout.older.reversed, ...layout.newer])
          if (!ThreadLayout.isDay(key)) key,
      ];
      expect(shown, container.pks);
      expect(layout.newer.last, n2.pk);
    });

    test('more new messages than a page after an empty list, while the '
        'newest of them went at the bottom meanwhile, page in after it in '
        'order: the window never holds a newer cursor behind a loaded '
        'message (second review of PR #243)', () async {
      final container = await _start(core);
      // A gap-fill stored 60 new messages; an empty list tells of them.
      final fresh = <MessageDto>[];
      for (var i = 0; i < 60; i++) {
        final message = _newMessage(core.history[_chat]!, body: 'n$i');
        core.history[_chat]!.add(message);
        fresh.add(message);
      }
      final hold = core.holdMessages = Completer<void>();
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      // The next batch tells the newest of them, while the page after the
      // newest loaded message is held.
      core.push([
        fakeMessagesChanged(_chat, [fresh.last.pk]),
      ]);
      await pumpEventQueue();
      core.holdMessages = null;
      hold.complete();
      await pumpEventQueue();
      for (var i = 0; i < 5 && !container.thread.live; i++) {
        await container.controller.loadNewer();
        await pumpEventQueue();
      }
      expect(container.thread.live, isTrue);
      final messages = container.thread.window.messages;
      expect(_inOrder(messages), isTrue, reason: '${container.pks.skip(40)}');
      expect(container.pks.sublist(container.pks.length - 61), [
        400,
        for (final m in fresh) m.pk,
      ]);
      final layout = container.thread.layout;
      final shown = [
        for (final key in [...layout.older.reversed, ...layout.newer])
          if (!ThreadLayout.isDay(key)) key,
      ];
      expect(shown, container.pks);
    });

    test('new messages an empty list pages in while the user reads older '
        'ones count for the button (R6)', () async {
      final container = await _start(core);
      container.controller.viewportChanged(
        const ThreadViewport(
          firstVisible: 380,
          lastVisible: 386,
          atBottom: false,
        ),
      );
      for (var i = 0; i < 3; i++) {
        core.history[_chat]!.add(_newMessage(core.history[_chat]!));
      }
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      expect(container.pks.last, core.history[_chat]!.last.pk);
      expect(container.thread.live, isTrue);
      expect(container.thread.newCount, 3);
    });

    test('after "too many to tell" while the user reads older ones, each new '
        'message counts once for the button, also the newest when it is '
        'told before its page comes (third review of PR #243)', () async {
      final container = await _start(core);
      void reading(int last) => container.controller.viewportChanged(
        ThreadViewport(
          firstVisible: last - 6,
          lastVisible: last,
          atBottom: false,
        ),
      );
      reading(386);
      final fresh = <MessageDto>[];
      for (var i = 0; i < 60; i++) {
        final message = _newMessage(core.history[_chat]!, body: 'n$i');
        core.history[_chat]!.add(message);
        fresh.add(message);
      }
      final hold = core.holdMessages = Completer<void>();
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      core.push([
        fakeMessagesChanged(_chat, [fresh.last.pk]),
      ]);
      await pumpEventQueue();
      core.holdMessages = null;
      hold.complete();
      await pumpEventQueue();
      // The user scrolls down as the pages come.
      for (var i = 0; i < 5 && !container.thread.live; i++) {
        reading(container.thread.window.newest!.pk);
        await container.controller.loadNewer();
        await pumpEventQueue();
      }
      expect(container.thread.live, isTrue);
      expect(container.pks.last, fresh.last.pk);
      expect(container.thread.newCount, 60);
    });

    test('a newer page in that fails, at its cursor or its page, leaves the '
        'window waiting for it, and the next one pages in, in order (third '
        'review of PR #243)', () async {
      final repository = _FlakyNewer(core);
      final container = await _start(core, repository: repository);
      for (var i = 0; i < 3; i++) {
        core.history[_chat]!.add(_newMessage(core.history[_chat]!));
      }
      repository.failAround = true;
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      expect(container.controller.inFlight, 0);
      expect(container.thread.window.newerMissing, isTrue);
      expect(container.thread.live, isFalse);
      repository.failNewer = true;
      await container.controller.loadNewer();
      await pumpEventQueue();
      expect(container.controller.inFlight, 0);
      expect(container.thread.window.newerMissing, isTrue);
      await container.controller.loadNewer();
      await pumpEventQueue();
      expect(container.thread.live, isTrue);
      expect(_inOrder(container.thread.window.messages), isTrue);
      expect(container.pks.last, core.history[_chat]!.last.pk);
      expect(container.controller.inFlight, 0);
    });

    test('a jump that fails with something other than a BridgeError ends: '
        'no progress, a failed result, and paging works', () async {
      final container = await _start(core, repository: _BrokenJumps(core));
      expect(
        await container.controller.jumpToDate(DateTime(2026, 6, 1)),
        JumpResult.failed,
      );
      expect(container.thread.jumping, isFalse);
      expect(
        await container.controller.jumpToMessage(_ref(history[10])),
        JumpResult.failed,
      );
      expect(container.thread.jumping, isFalse);
      await container.controller.loadOlder();
      expect(container.thread.window.length, 2 * kThreadPageSize);
    });

    test(
      'a page back that comes after the cap dropped the oldest page meanwhile '
      'is left out: the window stays without a hole',
      () async {
        final container = await _start(core, cap: 100);
        // No viewport yet: nothing is trimmed, so 150 are loaded.
        await container.controller.loadOlder();
        await container.controller.loadOlder();
        expect(container.thread.window.length, 150);
        final hold = core.holdMessages = Completer<void>();
        final load = container.controller.loadOlder();
        await pumpEventQueue();
        // The newest messages show: the oldest page goes.
        container.controller.viewportChanged(
          const ThreadViewport(
            firstVisible: 395,
            lastVisible: 400,
            atBottom: true,
          ),
        );
        expect(container.thread.window.oldest?.pk, 301);
        core.holdMessages = null;
        hold.complete();
        await load;
        await pumpEventQueue();
        final pks = container.pks;
        expect(pks, [for (var pk = pks.first; pk <= 400; pk++) pk]);
      },
    );

    test('a row an empty list pages in, inside the range, while an older page '
        'comes at the same end, goes where it sorts, each once', () async {
      final container = await _start(core);
      await container.controller.loadOlder();
      // A merge filed a message inside the loaded range.
      final merged = fakeMessage(
        pk: 5002,
        ts: history[339].ts,
        body: 'merged',
        chatId: _chat.chatId,
      );
      core.history[_chat]!.insert(340, merged);
      final hold = core.holdMessages = Completer<void>();
      final load = container.controller.loadOlder();
      await pumpEventQueue();
      core.push([fakeMessagesChanged(_chat, const [])]);
      await pumpEventQueue();
      core.holdMessages = null;
      hold.complete();
      await load;
      await pumpEventQueue();
      final messages = container.thread.window.messages;
      expect(_inOrder(messages), isTrue);
      expect(container.pks.where((pk) => pk == 5002), hasLength(1));
      expect(container.pks.first, 251);
      final at = container.pks.indexOf(5002);
      expect(container.pks[at - 1], 340);
    });
  });

  group('the cap (R9)', () {
    test('paging older past 600 drops the newest pages, re-anchored on a '
        'message that shows', () async {
      history = fakeHistory(_chat, count: 2000, end: _end);
      core = FakeCoreApi(history: {_chat: history});
      final container = await _start(core);
      var reanchors = 0;
      while (reanchors == 0) {
        final top = container.thread.window.messages.take(3).toList();
        container.controller.viewportChanged(
          ThreadViewport(
            firstVisible: top.first.pk,
            lastVisible: top.last.pk,
            atBottom: false,
            anchor: (pk: top.last.pk, shift: -50),
          ),
        );
        final before = container.thread.anchorVersion;
        await container.controller.loadOlder();
        if (container.thread.anchorVersion > before) reanchors++;
        expect(
          container.thread.window.length,
          lessThanOrEqualTo(kMessageWindowCap),
        );
        if (core.messagesCalls.length > 30) break;
      }
      expect(reanchors, greaterThan(0));
      expect(container.thread.anchorShift, -50);
      expect(container.thread.live, isFalse);
    });
  });
}
