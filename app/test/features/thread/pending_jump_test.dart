// A thread that opens for a search hit (spec M3-21, R5): it opens at the
// hit's message, highlighted, instead of the newest page.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';
import 'package:switchloft/features/thread/state/pending_jump.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';

const _chat = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000001@c.us',
);

const _other = ChatRef(
  serverId: 'server-1',
  session: 'default',
  chatId: '15550000002@c.us',
);

MsgRef _ref(MessageDto message) => MsgRef(
  serverId: _chat.serverId,
  session: _chat.session,
  msgId: message.msgId,
);

void main() {
  late FakeCoreApi core;
  late List<MessageDto> history;

  setUp(() {
    history = fakeHistory(_chat, count: 300, end: DateTime(2026, 12, 20, 18));
    core = FakeCoreApi(history: {_chat: history});
  });

  /// A container with [jump] pending, then the thread of [_chat] opened.
  Future<ProviderContainer> open(ThreadJump? jump) async {
    final container = ProviderContainer(
      overrides: [coreApiProvider.overrideWithValue(core)],
    );
    addTearDown(container.dispose);
    if (jump != null) container.read(pendingJumpProvider.notifier).set(jump);
    container.listen(threadControllerProvider(_chat), (_, _) {});
    await pumpEventQueue();
    return container;
  }

  test('a thread opens at the pending jump of its chat, highlighted, '
      'without the newest page, and takes it', () async {
    final target = history[100];
    final container = await open(ThreadJump(_chat, _ref(target)));
    final thread = container.read(threadControllerProvider(_chat));
    expect(core.messagesAroundCalls.map((call) => call.msg), [_ref(target)]);
    expect(core.messagesCalls, isEmpty, reason: 'no newest page first');
    expect(thread.loaded, isTrue);
    expect(thread.highlighted, target.pk);
    expect(thread.placement, ThreadPlacement.jump);
    expect(thread.window.contains(target.pk), isTrue);
    expect(container.read(pendingJumpProvider), isNull);
  });

  test('a pending jump to a message that is not stored opens at the newest '
      'page', () async {
    const missing = MsgRef(
      serverId: 'server-1',
      session: 'default',
      msgId: 'false_15550000001@c.us_NOPE',
    );
    final container = await open(const ThreadJump(_chat, missing));
    final thread = container.read(threadControllerProvider(_chat));
    expect(core.messagesAroundCalls, hasLength(1));
    expect(core.messagesCalls, hasLength(1));
    expect(core.messagesCalls.single.dir, Direction.older);
    expect(thread.loaded, isTrue);
    expect(thread.live, isTrue);
    expect(thread.highlighted, isNull);
  });

  test("another chat's pending jump is left for it", () async {
    final jump = ThreadJump(_other, _ref(history[5]));
    final container = await open(jump);
    expect(core.messagesAroundCalls, isEmpty);
    expect(core.messagesCalls, hasLength(1));
    expect(container.read(pendingJumpProvider), jump);
  });
}
