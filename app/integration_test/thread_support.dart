// The thread's integration tests (spec M3-10, AC1, AC2, AC7): the app's
// real UI in its window, on a FakeCoreApi that pages a generated chat.
// Adding a server stores its key in the OS keychain, so the same runs on
// the real core against waha-mock are the owner's. Not a test file.
import 'dart:async';

import 'package:flutter/scheduler.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/bridge/fake_history.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/thread/state/thread_controller.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';
import 'package:window_manager/window_manager.dart';

import 'spike_support.dart';

/// The chat the runs open: a direct chat of `server-1`'s `default` session.
final ChatRowDto threadSampleChat = fakeChat(
  pk: 1,
  displayName: 'Layla Hassan',
  lastTs: DateTime.now().millisecondsSinceEpoch ~/ 1000,
);

/// [threadSampleChat]'s history: [count] messages over two years, the
/// newest a minute ago. The same every run but for the times.
List<MessageDto> threadSampleHistory(int count) => fakeHistory(
  threadSampleChat.chat,
  count: count,
  end: DateTime.now().subtract(const Duration(minutes: 1)),
  contactName: 'Layla Hassan',
);

/// What a screenshot captures: the whole app.
const threadShotKey = ValueKey('thread-shot');

/// The app on a fake core with [history] and [overrides], its window on
/// top, and the sample chat, or [chat], open once its first page has come.
/// Returns the core.
Future<FakeCoreApi> openSampleThread(
  WidgetTester tester,
  List<MessageDto> history, {
  List<Override> overrides = const [],
  ChatRowDto? chat,
}) async {
  final row = chat ?? threadSampleChat;
  await startApp(tester); // the Rust core and the 1280×800 window
  final core =
      FakeCoreApi(
          chats: [row],
          sessions: [fakeSession()],
          history: {row.chat: history},
        )
        // As the real core does: an answer comes in a later event, never in
        // the microtasks of the frame that asked. Otherwise a page could land
        // between a scroll step and that frame's layout, and PageWatch would
        // count the step as a move.
        ..answerDelay = const Duration(milliseconds: 1);
  await tester.pumpWidget(
    RepaintBoundary(
      key: threadShotKey,
      child: ProviderScope(
        overrides: [coreApiProvider.overrideWithValue(core), ...overrides],
        child: const SwitchloftApp(),
      ),
    ),
  );
  await pumpUntil(
    tester,
    () => find.byKey(const ValueKey('inbox-list-view')).evaluate().isNotEmpty,
  );
  container(tester).read(inboxControllerProvider.notifier).open(row.chat);
  await pumpUntil(
    tester,
    () => find.byKey(const ValueKey('thread-scroll')).evaluate().isNotEmpty,
  );
  await pumpFor(tester);
  // macOS draws far fewer frames for covered windows, and almost none
  // while the display is off or the screen is locked. Keep this window on
  // top, and run this with the screen awake.
  final window = WindowManager.instance.getCurrent();
  window
    ?..isAlwaysOnTop = true
    ..show()
    ..focus();
  addTearDown(() => window?.isAlwaysOnTop = false);
  await pumpFor(tester);
  return core;
}

/// The app's providers.
ProviderContainer container(WidgetTester tester) =>
    ProviderScope.containerOf(tester.element(find.byType(SwitchloftApp)));

/// The sample thread's state.
ThreadState threadState(WidgetTester tester) =>
    container(tester).read(threadControllerProvider(threadSampleChat.chat));

/// The sample thread's controller.
ThreadController threadController(WidgetTester tester) =>
    container(tester)
        .read(threadControllerProvider(threadSampleChat.chat).notifier);

/// The thread's scroll position: the same one all along.
ScrollPosition threadPosition(WidgetTester tester) => tester
    .state<ScrollableState>(
      find.descendant(
        of: find.byKey(const ValueKey('thread-scroll')),
        matching: find.byType(Scrollable),
      ),
    )
    .position;

/// The messages that show, top to bottom, with their top edges.
List<({int pk, double top})> shownMessages(WidgetTester tester) {
  final viewport = tester.getRect(find.byKey(const ValueKey('thread-scroll')));
  final shown = <({int pk, double top})>[];
  for (final element in find.byType(TextBubble).evaluate()) {
    final box = element.renderObject;
    if (box is! RenderBox || !box.attached || !box.hasSize) continue;
    final top = box.localToGlobal(Offset.zero).dy;
    if (top + box.size.height > viewport.top && top < viewport.bottom) {
      shown.add((pk: (element.widget as TextBubble).message.pk, top: top));
    }
  }
  shown.sort((a, b) => a.top.compareTo(b.top));
  return shown;
}

/// The top edge of message [pk]'s bubble, if it is laid out.
double? messageTop(WidgetTester tester, int pk) {
  for (final element in find.byType(TextBubble).evaluate()) {
    if ((element.widget as TextBubble).message.pk != pk) continue;
    final box = element.renderObject;
    if (box is RenderBox && box.attached && box.hasSize) {
      return box.localToGlobal(Offset.zero).dy;
    }
  }
  return null;
}

/// Watches the first message that shows across every change of the
/// thread's entries (a page, a drop, a re-anchor): its top edge just before
/// the change is laid out, and again once it is, at the same scroll offset.
/// [moves] holds how far it moved each time; the scrollers hold still for
/// the frame after a change ([holding]).
class PageWatch {
  /// Starts watching.
  PageWatch(this.tester) {
    _subscription = container(tester).listen(
      threadControllerProvider(threadSampleChat.chat).select((s) => s.layout),
      (_, _) => _changed(),
    );
  }

  /// The test.
  final WidgetTester tester;

  /// How far the first message that showed moved at each change, in
  /// logical pixels.
  final List<double> moves = [];

  /// Whether a change waits for its layout: the scrollers don't move.
  bool get holding => _holding;
  bool _holding = false;

  late final ProviderSubscription<Object?> _subscription;

  void _changed() {
    final first = shownMessages(tester).firstOrNull;
    if (first == null) return;
    _holding = true;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      final top = messageTop(tester, first.pk);
      if (top != null) moves.add((top - first.top).abs());
      _holding = false;
    });
  }

  /// Stops watching.
  void close() => _subscription.close();
}

/// Moves [position] by [step] pixels at the start of every frame until
/// [done]. At an end it waits for the next page; while [watch] holds, it
/// waits a frame.
Future<void> scrollEachFrame(
  ScrollPosition position,
  double step,
  bool Function() done, {
  PageWatch? watch,
}) {
  final finished = Completer<void>();
  void onFrame(Duration _) {
    if (done()) {
      finished.complete();
      return;
    }
    if (watch == null || !watch.holding) {
      final target = (position.pixels + step).clamp(
        position.minScrollExtent,
        position.maxScrollExtent,
      );
      if (target != position.pixels) position.jumpTo(target);
    }
    SchedulerBinding.instance.scheduleFrameCallback(onFrame);
  }

  SchedulerBinding.instance.scheduleFrameCallback(onFrame);
  return finished.future;
}
