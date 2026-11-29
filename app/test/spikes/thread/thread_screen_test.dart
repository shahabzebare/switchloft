import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/spikes/thread/bubbles.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';

import 'fake_thread_source.dart';

void main() {
  Future<ThreadSpikeScreenState> pumpThread(
    WidgetTester tester,
    FakeThreadSource source,
  ) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(home: ThreadSpikeScreen(source: source)),
    );
    if (source.manual) source.completeNext();
    await tester.pump();
    await tester.pump();
    return tester.state<ThreadSpikeScreenState>(find.byType(ThreadSpikeScreen));
  }

  /// The top-left corner of every bubble on screen, by pk.
  Map<int, Offset> bubblesOnScreen(WidgetTester tester) => {
    for (final element in find.byType(MessageBubble).evaluate())
      (element.widget.key! as ValueKey<int>).value: tester.getTopLeft(
        find.byKey(element.widget.key!),
      ),
  };

  void expectSamePlaces(Map<int, Offset> before, Map<int, Offset> after) {
    expect(before, isNotEmpty);
    for (final MapEntry(key: pk, value: place) in before.entries) {
      expect(after[pk], place, reason: 'pk $pk moved');
    }
  }

  SliverChildBuilderDelegate delegateOf(Widget sliver) =>
      (sliver as SliverList).delegate as SliverChildBuilderDelegate;

  testWidgets('the thread is a reversed list of SliverLists keyed by pk, '
      'history at the centre (R2, deviation: two slivers)', (tester) async {
    final state = await pumpThread(tester, FakeThreadSource(200));
    var view = tester.widget<CustomScrollView>(find.byType(CustomScrollView));
    expect(view.reverse, isTrue);
    expect(view.slivers, hasLength(2));
    final [newer, history] = view.slivers;
    expect(view.center, history.key);

    final older = delegateOf(history);
    expect(older.findChildIndexCallback, isNotNull);
    expect(older.findChildIndexCallback!(const ValueKey<int>(200)), 0);
    expect(older.findChildIndexCallback!(const ValueKey<int>(199)), 1);
    expect(older.findChildIndexCallback!(const ValueKey<int>(5)), isNull);
    expect(delegateOf(newer).childCount, 0);

    // Index 0 of the history, the newest message, is the lowest bubble.
    final places = bubblesOnScreen(tester);
    final lowest = places.entries.reduce(
      (a, b) => a.value.dy > b.value.dy ? a : b,
    );
    expect(lowest.key, 200);

    // Messages added later go below the centre, in order, and never change
    // the index of anything already in the list.
    state.controller
      ..addMessage('a')
      ..addMessage('b');
    await tester.pump();
    view = tester.widget<CustomScrollView>(find.byType(CustomScrollView));
    final added = delegateOf(view.slivers.first);
    expect(added.childCount, 2);
    expect(added.findChildIndexCallback!(const ValueKey<int>(201)), 0);
    expect(added.findChildIndexCallback!(const ValueKey<int>(202)), 1);
    expect(added.findChildIndexCallback!(const ValueKey<int>(200)), isNull);
    expect(
      delegateOf(view.slivers.last)
          .findChildIndexCallback!(const ValueKey<int>(200)),
      0,
    );
  });

  testWidgets('scrolling up loads older pages and stops at the oldest (R3)', (
    tester,
  ) async {
    final source = FakeThreadSource(120);
    final state = await pumpThread(tester, source);
    expect(source.requests, [(null, 50)], reason: 'one page fills the screen');

    for (var i = 0; i < 40; i++) {
      final position = state.scrollController.position;
      state.scrollController.jumpTo(position.maxScrollExtent);
      await tester.pump();
      await tester.pump();
    }
    expect(source.requests, [(null, 50), (71, 50), (21, 50)]);
    expect(state.controller.reachedOldest, isTrue);
    expect(find.byKey(const ValueKey<int>(1)), findsOneWidget);
  });

  testWidgets('loads before the top comes into view, one page at a time (R3)', (
    tester,
  ) async {
    final source = FakeThreadSource(400, manual: true);
    final state = await pumpThread(tester, source);
    final scroll = state.scrollController;

    // Scroll up in small steps until a request starts.
    for (var i = 0; i < 100 && source.waiting == 0; i++) {
      scroll.jumpTo(scroll.position.pixels + 100);
      await tester.pump();
    }
    expect(source.waiting, 1);
    final position = scroll.position;
    final above = position.maxScrollExtent - position.pixels;
    expect(above, lessThan(1.5 * position.viewportDimension));
    expect(above, greaterThan(1.5 * position.viewportDimension - 101));

    // More scrolling while the request is out starts no second one.
    scroll.jumpTo(scroll.position.maxScrollExtent);
    await tester.pump();
    expect(source.requests, hasLength(2));
    source.completeNext();
    await tester.pump();
  });

  testWidgets('an older page never moves the messages on screen (R4)', (
    tester,
  ) async {
    final source = FakeThreadSource(400, manual: true);
    final state = await pumpThread(tester, source);
    final scroll = state.scrollController;

    for (var page = 0; page < 3; page++) {
      for (var i = 0; i < 200 && source.waiting == 0; i++) {
        scroll.jumpTo(scroll.position.pixels + 150);
        await tester.pump();
      }
      expect(source.waiting, 1, reason: 'page ${page + 2} requested');
      final before = bubblesOnScreen(tester);
      final pixels = scroll.position.pixels;

      source.completeNext();
      await tester.pump();
      await tester.pump();

      expectSamePlaces(before, bubblesOnScreen(tester));
      expect(scroll.position.pixels, pixels);
    }
    expect(state.controller.messages, hasLength(200));
  });

  testWidgets('a new message shows at the bottom when there, '
      'and leaves the view alone when scrolled up (R5, AC2)', (tester) async {
    final state = await pumpThread(tester, FakeThreadSource(120));
    final scroll = state.scrollController;
    final viewport = tester.getRect(find.byType(CustomScrollView));

    // 1. At the bottom: the new message is the lowest bubble, fully in view.
    expect(scroll.position.pixels, 0);
    await tester.tap(find.byKey(const ValueKey('add-message')));
    await tester.pump();
    await tester.pump();
    final first = tester.getRect(find.byKey(const ValueKey<int>(121)));
    expect(
      viewport.top <= first.top && first.bottom <= viewport.bottom,
      isTrue,
      reason: '$first in $viewport',
    );
    final places = bubblesOnScreen(tester);
    expect(places.entries.every((e) => e.value.dy <= first.top), isTrue);

    // 2. Scrolled up: nothing on screen moves, and the new message waits
    // below the view.
    scroll.jumpTo(600);
    await tester.pump();
    final before = bubblesOnScreen(tester);
    await tester.tap(find.byKey(const ValueKey('add-message')));
    await tester.pump();
    await tester.pump();
    expect(state.controller.messages.first.pk, 122);
    expectSamePlaces(before, bubblesOnScreen(tester));
    expect(find.byKey(const ValueKey<int>(122)), findsNothing);

    // Scrolling back down shows it at the bottom.
    scroll.jumpTo(scroll.position.minScrollExtent);
    await tester.pump();
    expect(find.byKey(const ValueKey<int>(122)), findsOneWidget);
  });

  testWidgets('the add button waits for the first page', (tester) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final source = FakeThreadSource(120, manual: true);
    await tester.pumpWidget(
      MaterialApp(home: ThreadSpikeScreen(source: source)),
    );
    IconButton add() =>
        tester.widget<IconButton>(find.byKey(const ValueKey('add-message')));
    expect(add().onPressed, isNull);
    source.completeNext();
    await tester.pump();
    expect(add().onPressed, isNotNull);
  });

  testWidgets('a failed page shows the error and a retry button', (
    tester,
  ) async {
    final source = FakeThreadSource(120)..failNext = StateError('disk');
    await pumpThread(tester, source);
    expect(find.byKey(const ValueKey('thread-error')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('thread-retry')));
    await tester.pump();
    await tester.pump();
    expect(find.byKey(const ValueKey('thread-error')), findsNothing);
    expect(find.byKey(const ValueKey<int>(120)), findsOneWidget);
  });

  testWidgets('auto-scroll moves the same distance every frame (R11)', (
    tester,
  ) async {
    final state = await pumpThread(tester, FakeThreadSource(300));
    final scroll = state.scrollController;
    var done = false;
    unawaited(
      state.runAutoScroll(pixelsPerSecond: 1200).then((_) => done = true),
    );
    final refresh = tester.view.display.refreshRate;
    final start = scroll.position.pixels;
    final steps = <double>[];
    var last = start;
    for (var i = 0; i < 5; i++) {
      // A long pump is still one frame: the step doesn't depend on time.
      await tester.pump(const Duration(milliseconds: 100));
      steps.add(scroll.position.pixels - last);
      last = scroll.position.pixels;
    }
    expect(steps.skip(1), everyElement(closeTo(1200 / refresh, 0.001)));
    // Let it finish, so no frame callback or timer outlives the test.
    for (var i = 0; i < 20000 && !done; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(done, isTrue);
  });

  testWidgets('auto-scroll goes to the oldest message and back (R11)', (
    tester,
  ) async {
    final source = FakeThreadSource(300);
    final state = await pumpThread(tester, source);
    var done = false;
    final run = state.runAutoScroll(pixelsPerSecond: 40000);
    unawaited(run.then((_) => done = true));
    for (var i = 0; i < 3000 && !done; i++) {
      await tester.pump(const Duration(milliseconds: 16));
    }
    expect(done, isTrue);
    expect(state.controller.reachedOldest, isTrue);
    expect(state.controller.messages, hasLength(300));
    expect(state.scrollController.position.pixels, 0);
    // flutter_test produces no FrameTimings, so the report is empty here.
    expect((await run).frames, 0);
  });
}
