// What the core is told about the window (spec M3-10, R7, AC5): the chat
// whose thread shows, and whether the window does, each change once.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';

import '../../support/switchloft_app.dart';

void main() {
  testWidgets('opening a chat, switching, closing it, hiding and showing the '
      'window each tell the core once (AC5)', (tester) async {
    final a = fakeChat(pk: 2, lastTs: 1767139300);
    final b = fakeChat(pk: 1, lastTs: 1767139200);
    final end = DateTime(2026, 12, 20, 18);
    final core = FakeCoreApi(
      chats: [a, b],
      history: {
        a.chat: fakeHistory(a.chat, count: 30, end: end),
        b.chat: fakeHistory(b.chat, count: 30, end: end),
      },
    );
    await pumpSwitchloft(tester, core: core);
    await tester.pumpAndSettle();
    expect(core.windowStates, isEmpty, reason: 'the core starts like this');

    await tester.tap(find.byKey(ValueKey<ChatRef>(a.chat)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<ChatRef>(b.chat)));
    await tester.pumpAndSettle();
    // The open chat goes: no thread shows.
    core.chats.remove(b);
    core.push([UiEvent.chatRemoved(chat: b.chat)]);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('thread-scroll')), findsNothing);

    final binding = tester.binding;
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
    ]) {
      binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pump();
    for (final state in [
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ]) {
      binding.handleAppLifecycleStateChanged(state);
    }
    await tester.pump();

    expect(core.windowStates, [
      (visible: true, focusedChat: a.chat),
      (visible: true, focusedChat: b.chat),
      (visible: true, focusedChat: null),
      (visible: false, focusedChat: null),
      (visible: true, focusedChat: null),
    ]);
  });
}
