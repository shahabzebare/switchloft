// The UiEventDispatcher on a fake stream of batches (spec M1-17, R8, AC4).
import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/events/ui_event_dispatcher.dart';

const _office = SessionRef(serverId: 'server-1', name: 'default');
const _home = SessionRef(serverId: 'server-1', name: 'home');
const _storeError = BridgeError(code: ErrorCode.store, message: 'disk full');
const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '100000000000001@lid',
);
const _phone = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550001111@c.us',
);

void main() {
  late StreamController<UiEventBatch> core;
  late UiEventDispatcher dispatcher;
  late int listens;
  late bool cancelled;

  setUp(() {
    listens = 0;
    cancelled = false;
    core = StreamController(
      sync: true,
      onListen: () => listens++,
      onCancel: () => cancelled = true,
    );
    dispatcher = UiEventDispatcher(core.stream);
  });
  tearDown(() async {
    await dispatcher.dispose();
    // Not awaited: with nobody listening, it would wait for ever.
    unawaited(core.close());
  });

  void push(List<UiEvent> events) => core.add(UiEventBatch(events: events));

  final server1 = UiEvent.serverChanged(fakeServer());
  final server2 = UiEvent.serverChanged(fakeServer(id: 'server-2'));
  final officeUp = UiEvent.sessionUpsert(fakeSession());
  final homeUp = UiEvent.sessionUpsert(fakeSession(name: 'home'));
  const officeGone = UiEvent.sessionRemoved(_office);
  const officeStatus = UiEvent.sessionStatus(
    session: _office,
    status: SessionStatusDto.starting(),
    statusData: StatusDataDto.none(),
  );
  const probe = UiEvent.probeProgress(
    requestId: 'server-1',
    step: ProbeStepDto.normalize,
    state: ProbeStateDto.running,
  );
  const error = UiEvent.error(_storeError);
  const photo = MsgRef(
    serverId: 'server-1',
    session: 'default',
    msgId: 'false_15550001111@c.us_3EB0PHOTO',
  );
  const photoReady = UiEvent.mediaReady(
    msg: photo,
    variant: MediaVariant.original,
    path: '/cache/media/ab/abcd',
    width: 64,
    height: 48,
  );
  const photoThumb = UiEvent.mediaReady(
    msg: photo,
    variant: MediaVariant.thumb,
    path: '/cache/media/ab/abcd-thumb',
  );

  const chatChanged = UiEvent.chatChanged(chat: _chat, lastTs: 9, pk: 4);
  const chatRemoved = UiEvent.chatRemoved(chat: _chat, mergedInto: _phone);
  const otherChanged = UiEvent.chatChanged(chat: _phone, lastTs: 8, pk: 5);

  group('a key', () {
    test('of each event: its type and the thing it is about', () {
      expect(
        UiEventKey.of(server1),
        const UiEventKey(UiEventType.server, 'server-1'),
      );
      for (final event in [officeUp, officeGone, officeStatus]) {
        expect(
          UiEventKey.of(event),
          const UiEventKey(UiEventType.session, _office),
        );
      }
      expect(
        UiEventKey.of(probe),
        const UiEventKey(UiEventType.probe, 'server-1'),
      );
      expect(UiEventKey.of(error), const UiEventKey(UiEventType.error));
      for (final event in [photoReady, photoThumb]) {
        expect(
          UiEventKey.of(event),
          const UiEventKey(UiEventType.media, photo),
        );
      }
      for (final event in [chatChanged, chatRemoved]) {
        expect(UiEventKey.of(event), const UiEventKey(UiEventType.chat, _chat));
      }
      expect(
        UiEventKey.of(
          const UiEvent.sendRestricted(
            session: _office,
            restriction: RestrictionDto.reachoutTimelock,
            resetsAt: 1784477333,
          ),
        ),
        const UiEventKey(UiEventType.restriction, _office),
      );
    });

    test('is equal to a key with the same type and id', () {
      const a = UiEventKey(UiEventType.server, 'x');
      expect(a, const UiEventKey(UiEventType.server, 'x'));
      expect(a.hashCode, const UiEventKey(UiEventType.server, 'x').hashCode);
      expect(a, isNot(const UiEventKey(UiEventType.probe, 'x')));
      expect(a, isNot(const UiEventKey(UiEventType.server, 'y')));
      expect(a, isNot(const UiEventKey(UiEventType.server)));
    });
  });

  test('a handler gets only the events for its key (AC4)', () {
    final got = <UiEvent>[];
    dispatcher.listen(
      const UiEventKey(UiEventType.server, 'server-1'),
      got.add,
    );
    push([server2, server1, officeUp, probe, error]);
    expect(got, [server1]);
  });

  test("a message's media handler gets each of its files (spec M3-12)", () {
    final got = <UiEvent>[];
    dispatcher.listen(const UiEventKey(UiEventType.media, photo), got.add);
    const other = UiEvent.mediaReady(
      msg: MsgRef(serverId: 'server-1', session: 'default', msgId: 'other'),
      variant: MediaVariant.original,
      path: '/cache/media/cd/cdef',
    );
    push([other, photoReady, officeUp, photoThumb]);
    expect(got, [photoReady, photoThumb]);
  });

  test("a chat's handler gets its changes and removal; the inbox's gets "
      "every chat's, in order (spec M3-09, R11)", () {
    final one = <UiEvent>[];
    final every = <UiEvent>[];
    dispatcher
      ..listen(const UiEventKey(UiEventType.chat, _chat), one.add)
      ..listen(const UiEventKey(UiEventType.chat), every.add);
    push([chatChanged, otherChanged, officeUp, chatRemoved]);
    expect(one, [chatChanged, chatRemoved]);
    expect(every, [chatChanged, otherChanged, chatRemoved]);
  });

  test("a thread's handler gets its chat's changed messages, and not the "
      "chat's row changes (spec M3-10, R8, R10)", () {
    final messages = UiEvent.messagesChanged(
      chat: _chat,
      pks: Int64List.fromList([7, 8]),
    );
    final others = UiEvent.messagesChanged(
      chat: _phone,
      pks: Int64List.fromList([9]),
    );
    final thread = <UiEvent>[];
    final rows = <UiEvent>[];
    dispatcher
      ..listen(const UiEventKey(UiEventType.messages, _chat), thread.add)
      ..listen(const UiEventKey(UiEventType.chat, _chat), rows.add);
    expect(
      UiEventKey.of(messages),
      const UiEventKey(UiEventType.messages, _chat),
    );
    push([messages, chatChanged, others, chatRemoved]);
    expect(thread, [messages]);
    expect(rows, [chatChanged, chatRemoved]);
  });

  test('a session handler gets only its own session (AC4)', () {
    final office = <UiEvent>[];
    final home = <UiEvent>[];
    dispatcher
      ..listen(const UiEventKey(UiEventType.session, _office), office.add)
      ..listen(const UiEventKey(UiEventType.session, _home), home.add);
    push([officeUp, homeUp, officeStatus, server1]);
    expect(office, [officeUp, officeStatus]);
    expect(home, [homeUp]);
  });

  test('a handler for a whole type gets every event of it, in order', () {
    final got = <UiEvent>[];
    dispatcher.listen(const UiEventKey(UiEventType.server), got.add);
    push([server2, officeUp, server1]);
    expect(got, [server2, server1]);
  });

  test('an error, which has no id, reaches each error handler once', () {
    final got = <UiEvent>[];
    dispatcher.listen(const UiEventKey(UiEventType.error), got.add);
    push([error, server1]);
    expect(got, [error]);
  });

  test('a handler stops after it is disposed (AC4)', () {
    final got = <UiEvent>[];
    final listener = dispatcher.listen(
      const UiEventKey(UiEventType.server, 'server-1'),
      got.add,
    );
    push([server1]);
    expect(listener.isDisposed, isFalse);
    listener.dispose();
    expect(listener.isDisposed, isTrue);
    push([server1]);
    expect(got, [server1]);
    listener.dispose(); // twice does nothing
  });

  test('a handler disposed in a batch gets nothing more of it (AC4)', () {
    final got = <UiEvent>[];
    late UiEventListener listener;
    listener = dispatcher.listen(const UiEventKey(UiEventType.server), (event) {
      got.add(event);
      listener.dispose();
    });
    push([server1, server2]);
    expect(got, [server1]);
  });

  test('a handler added in a batch starts with the next event', () {
    final late = <UiEvent>[];
    dispatcher.listen(const UiEventKey(UiEventType.server, 'server-1'), (_) {
      dispatcher.listen(const UiEventKey(UiEventType.server), late.add);
    });
    push([server1, server2]);
    expect(late, [server2]);
  });

  group('a session that went and came back in one batch (#36)', () {
    /// Applies a session's events in the order the handler gets them.
    Map<SessionRef, SessionDto> sessionsAfter(List<UiEvent> batch) {
      final sessions = <SessionRef, SessionDto>{};
      dispatcher.listen(const UiEventKey(UiEventType.session, _office), (
        event,
      ) {
        switch (event) {
          case UiEvent_SessionUpsert(:final field0):
            sessions[_office] = field0;
          case UiEvent_SessionRemoved():
            sessions.remove(_office);
          default:
        }
      });
      push(batch);
      return sessions;
    }

    test('[SessionRemoved, SessionUpsert] reach its handler in that order', () {
      final got = <UiEvent>[];
      dispatcher.listen(
        const UiEventKey(UiEventType.session, _office),
        got.add,
      );
      push([officeGone, officeUp]);
      expect(got, [officeGone, officeUp]);
    });

    test('so it is there after [SessionRemoved, SessionUpsert]', () {
      expect(sessionsAfter([officeGone, officeUp]).keys, [_office]);
    });

    test(
      'and gone after SessionRemoved twice, the second changing nothing',
      () {
        final got = <UiEvent>[];
        dispatcher.listen(const UiEventKey(UiEventType.session), got.add);
        expect(
          sessionsAfter([officeGone, officeUp, officeGone, officeGone]),
          isEmpty,
        );
        expect(got, [officeGone, officeUp, officeGone, officeGone]);
      },
    );
  });

  test('listens to the core once, for any number of handlers (R8)', () {
    for (final type in UiEventType.values) {
      dispatcher
        ..listen(UiEventKey(type), (_) {})
        ..listen(UiEventKey(type, 'x'), (_) {});
    }
    push([server1, error]);
    expect(listens, 1);
  });

  test('dispose stops listening to the core', () async {
    final got = <UiEvent>[];
    dispatcher.listen(const UiEventKey(UiEventType.server), got.add);
    await dispatcher.dispose();
    expect(cancelled, isTrue);
    expect(got, isEmpty);
  });

  test('an error on the stream reaches the error handlers as an event', () {
    final got = <UiEvent>[];
    dispatcher.listen(const UiEventKey(UiEventType.error), got.add);
    core
      ..addError(_storeError)
      ..addError(StateError('the codec broke'));
    expect(got, [
      error,
      isA<UiEvent_Error>().having(
        (event) => event.field0,
        'error',
        isA<BridgeError>()
            .having((error) => error.code, 'code', ErrorCode.internal)
            .having(
              (error) => error.message,
              'message',
              contains('the codec broke'),
            ),
      ),
    ]);
  });

  test('a handler that throws does not keep the event from the others', () {
    final reported = <FlutterErrorDetails>[];
    final onError = FlutterError.onError;
    FlutterError.onError = reported.add;
    addTearDown(() => FlutterError.onError = onError);

    final got = <UiEvent>[];
    dispatcher
      ..listen(
        const UiEventKey(UiEventType.server),
        (_) => throw StateError('x'),
      )
      ..listen(const UiEventKey(UiEventType.server), got.add);
    push([server1, server2]);
    expect(got, [server1, server2]);
    expect(reported, hasLength(2));
    expect(reported.first.exception, isA<StateError>());
  });
}
