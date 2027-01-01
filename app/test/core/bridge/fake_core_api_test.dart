// What other tests rely on when they use FakeCoreApi (spec M1-16, R8).
import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';

const config = InitConfig(
  appDataDir: '/data',
  cacheDir: '/cache',
  logsDir: '/logs',
  locale: 'en',
  platform: 'macos',
);

AddServerInput add({String? name}) => AddServerInput(
  requestId: 'req-1',
  name: name,
  baseUrl: 'https://new.example.com',
  apiKey: 'key',
);

void main() {
  test('returns the DTOs it was given', () async {
    final other = fakeSession(serverId: 'server-2');
    const caps = CapsDto(
      capabilities: [
        CapabilityDto(action: ActionDto.merge, support: SupportDto.yes()),
      ],
    );
    final CoreApi core = FakeCoreApi(
      servers: [fakeServer()],
      sessions: [fakeSession(), other],
      settings: {'language': '"ar"'},
      caps: caps,
    );
    expect(await core.init(config), await core.init(config));
    expect(await core.listServers(), [fakeServer()]);
    expect(await core.listSessions(), [fakeSession(), other]);
    expect(await core.listSessions(serverId: 'server-2'), [other]);
    expect(
      await core.capabilities(
        const SessionRef(serverId: 'server-1', name: 'default'),
      ),
      caps,
    );
    expect(await core.getSettings(), [
      const SettingDto(name: 'language', valueJson: '"ar"'),
    ]);
  });

  test('its calls change what it returns', () async {
    final core = FakeCoreApi(
      servers: [fakeServer()],
      sessions: [fakeSession()],
    );
    final added = await core.addServer(add());
    expect(added.name, 'new.example.com');
    expect(added.baseUrl, 'https://new.example.com');
    final renamed = await core.updateServer(
      added.id,
      const ServerPatchInput(name: 'Home'),
    );
    expect((renamed.id, renamed.name), (added.id, 'Home'));
    expect(await core.listServers(), [fakeServer(), renamed]);

    await core.removeServer('server-1');
    expect(await core.listServers(), [renamed]);
    expect(await core.listSessions(), isEmpty);

    await core.setSetting('appearance.theme', '"dark"');
    expect(core.settings, {'appearance.theme': '"dark"'});
    const chat = ChatRef(serverId: 'a', session: 'b', chatId: 'c@c.us');
    await core.setWindowState(visible: false, focusedChat: chat);
    expect(core.windowStates, [(visible: false, focusedChat: chat)]);
    await core.setWindowFocus(false);
    await core.setWindowFocus(true);
    expect(core.windowFocus, [false, true]);
    await core.noteUserInput();
    expect(core.userInputs, 1);
    await core.markRead(chat);
    expect(core.markReadCalls, [chat]);
    expect(await core.markReadOnPhone(chat), isTrue);
    core.markReadOnPhoneResult = false;
    expect(await core.markReadOnPhone(chat), isFalse);
    expect(core.markReadOnPhoneCalls, [chat, chat]);
  });

  test('markRead has its own next error: the app makes it on its own '
      '(spec M3-18)', () async {
    final core = FakeCoreApi();
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    const chat = ChatRef(serverId: 'a', session: 'b', chatId: 'c@c.us');
    core.nextError = error;
    await core.markRead(chat);
    expect(core.markReadCalls, [chat]);
    await expectLater(core.markReadOnPhone(chat), throwsA(error));
    core.nextMarkReadError = error;
    await expectLater(core.markRead(chat), throwsA(error));
    expect(core.markReadCalls, [chat]);
  });

  test('the window calls have their own next error, so input from a click '
      "doesn't use up the one a test is about", () async {
    final core = FakeCoreApi();
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    core.nextError = error;
    await core.noteUserInput();
    await core.setWindowFocus(true);
    expect(core.userInputs, 1);
    expect(core.windowFocus, [true]);
    await expectLater(core.getSettings(), throwsA(error));

    for (final call in <Future<void> Function()>[
      () => core.setWindowFocus(false),
      core.noteUserInput,
    ]) {
      core.nextWindowError = error;
      await expectLater(call(), throwsA(error));
    }
    expect(core.userInputs, 1);
    expect(core.windowFocus, [true]);
  });

  test('throws the next error once', () async {
    final core = FakeCoreApi();
    const error = BridgeError(code: ErrorCode.store, message: 'disk full');
    final calls = <Future<Object?> Function()>[
      () => core.init(config),
      () => core.setWindowState(visible: true),
      () => core.addServer(add()),
      () => core.updateServer('a', const ServerPatchInput()),
      () => core.removeServer('a'),
      core.listServers,
      core.listSessions,
      () => core.capabilities(const SessionRef(serverId: 'a', name: 'b')),
      core.getSettings,
      () => core.setSetting('language', '"ar"'),
    ];
    for (final call in calls) {
      core.nextError = error;
      await expectLater(call(), throwsA(error));
    }
    expect(core.settings, isEmpty);
    expect(await core.listServers(), isEmpty);
    await expectLater(
      core.updateServer('gone', const ServerPatchInput(name: 'x')),
      throwsA(
        isA<BridgeError>().having((e) => e.code, 'code', ErrorCode.notFound),
      ),
    );
  });

  test('pushes scripted batches while a server is added', () async {
    final core = FakeCoreApi();
    UiEvent step(ProbeStepDto step, ProbeStateDto state) =>
        UiEvent.probeProgress(requestId: 'req-1', step: step, state: state);
    core.onAddServer = (input) async {
      core
        ..push([step(ProbeStepDto.ping, ProbeStateDto.running)])
        ..push([step(ProbeStepDto.ping, ProbeStateDto.failed)]);
      throw const BridgeError(code: ErrorCode.notWaha, message: 'no');
    };
    final seen = <UiEvent>[];
    final listening = core.uiEvents().listen(
      (batch) => seen.addAll(batch.events),
    );
    await expectLater(core.addServer(add()), throwsA(isA<BridgeError>()));
    await pumpEventQueue();
    expect(seen, [
      step(ProbeStepDto.ping, ProbeStateDto.running),
      step(ProbeStepDto.ping, ProbeStateDto.failed),
    ]);
    await listening.cancel();
  });

  test('keeps batches until somebody listens, and has one listener', () async {
    final core = FakeCoreApi()..push([UiEvent.serverChanged(fakeServer())]);
    final first = core.uiEvents();
    final firstBatches = first.toList();
    await pumpEventQueue();
    final second = <UiEventBatch>[];
    final listening = core.uiEvents().listen(second.add);
    expect((await firstBatches).length, 1, reason: 'the old stream ends');
    core.push([UiEvent.sessionUpsert(fakeSession())]);
    await pumpEventQueue();
    expect(second.single.events, [UiEvent.sessionUpsert(fakeSession())]);
    await listening.cancel();
  });

  group('the inbox (spec M3-09)', () {
    const all = InboxQuery(
      sessions: [],
      unreadOnly: false,
      groupsOnly: false,
      archived: false,
      limit: 50,
    );
    final direct = fakeChat(pk: 1, lastTs: 30, unread: 2);
    final group = fakeChat(pk: 2, lastTs: 30, kind: ChatKindDto.group);
    final archived = fakeChat(pk: 3, lastTs: 40, archived: true);
    final status = fakeChat(
      pk: 4,
      lastTs: 50,
      kind: ChatKindDto.status,
      chatId: 'status@broadcast',
    );
    final channel = fakeChat(
      pk: 5,
      lastTs: 50,
      kind: ChatKindDto.channel,
      chatId: '120363000000000005@newsletter',
    );
    final home = fakeChat(pk: 6, lastTs: 10, session: 'home');
    final labelled = fakeChat(pk: 7, lastTs: 5);

    FakeCoreApi core() => FakeCoreApi(
      chats: [home, labelled, direct, group, archived, status, channel],
      chatLabels: {
        labelled.chat: {'7'},
      },
    );

    List<int> pks(List<ChatRowDto> rows) => [for (final row in rows) row.pk];

    test('lists as the core does: newest first, then the higher pk, '
        'never a status chat or a channel, and records each query', () async {
      final fake = core();
      final page = await fake.inbox(all);
      expect(pks(page.items), [2, 1, 6, 7]);
      expect(page.next, isNull);
      expect(fake.inboxQueries, [all]);
    });

    test('each filter lists its chats', () async {
      final fake = core();
      Future<List<int>> list(InboxQuery query) async =>
          pks((await fake.inbox(query)).items);
      InboxQuery with_({
        List<SessionRef> sessions = const [],
        bool unreadOnly = false,
        bool groupsOnly = false,
        String? labelId,
        bool archived = false,
      }) => InboxQuery(
        sessions: sessions,
        unreadOnly: unreadOnly,
        groupsOnly: groupsOnly,
        labelId: labelId,
        archived: archived,
        limit: 50,
      );
      expect(await list(with_(unreadOnly: true)), [1]);
      expect(await list(with_(groupsOnly: true)), [2]);
      expect(await list(with_(archived: true)), [3]);
      expect(await list(with_(labelId: '7')), [7]);
      expect(
        await list(
          with_(
            sessions: const [SessionRef(serverId: 'server-1', name: 'home')],
          ),
        ),
        [6],
      );
    });

    test('pages by a cursor of its own, from below the last chat', () async {
      final fake = FakeCoreApi(
        chats: [
          for (var pk = 1; pk <= 7; pk++) fakeChat(pk: pk, lastTs: pk ~/ 2),
        ],
      );
      const three = InboxQuery(
        sessions: [],
        unreadOnly: false,
        groupsOnly: false,
        archived: false,
        limit: 3,
      );
      final seen = <int>[];
      Cursor? cursor;
      do {
        final page = await fake.inbox(
          InboxQuery(
            sessions: three.sessions,
            unreadOnly: false,
            groupsOnly: false,
            archived: false,
            cursor: cursor,
            limit: 3,
          ),
        );
        expect(page.items.length, lessThanOrEqualTo(3));
        seen.addAll(pks(page.items));
        cursor = page.next;
      } while (cursor != null);
      expect(seen, [7, 6, 5, 4, 3, 2, 1]);
      expect(fake.inboxQueries, hasLength(3));
    });

    test('chatRows reads the chats the filter lists, in its order, and '
        'refuses more than 200', () async {
      final fake = core();
      final rows = await fake.chatRows(all, [
        home.chat,
        status.chat,
        archived.chat,
        direct.chat,
        group.chat,
        const ChatRef(serverId: 'server-1', session: 'default', chatId: 'x'),
      ]);
      expect(pks(rows), [2, 1, 6]);
      expect(fake.chatRowsCalls.single.query, all);
      expect(fake.chatRowsCalls.single.chats, hasLength(6));
      await expectLater(
        fake.chatRows(all, List.filled(201, direct.chat)),
        throwsA(
          isA<BridgeError>().having(
            (error) => error.code,
            'code',
            ErrorCode.invalidInput,
          ),
        ),
      );
    });

    test('holds a page while holdInbox is set', () async {
      final fake = core()..holdInbox = Completer();
      var answered = false;
      unawaited(fake.inbox(all).then((_) => answered = true));
      await pumpEventQueue();
      expect(answered, isFalse);
      fake.holdInbox!.complete();
      await pumpEventQueue();
      expect(answered, isTrue);
    });

    test(
      'holds the next chatRows answer only, read when it was asked',
      () async {
        final fake = core();
        final hold = fake.holdChatRows = Completer();
        final first = fake.chatRows(all, [direct.chat]);
        fake.chats.remove(direct);
        expect(await fake.chatRows(all, [direct.chat]), isEmpty);
        var answered = false;
        unawaited(first.then((_) => answered = true));
        await pumpEventQueue();
        expect(answered, isFalse);
        hold.complete();
        expect((await first).single.pk, direct.pk);
      },
    );
  });
}
