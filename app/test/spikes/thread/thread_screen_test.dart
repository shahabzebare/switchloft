import 'dart:async';
import 'dart:io';
import 'dart:math' as math;

import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/spikes/thread/bubbles.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';

import 'fake_thread_source.dart';

void main() {
  Future<ThreadSpikeScreenState> pumpThread(
    WidgetTester tester,
    FakeThreadSource source, {
    math.Random? random,
    DatePicker? pickDate,
    int pageSize = 50,
    int radius = 50,
    bool answerFirstPage = true,
  }) async {
    tester.view.physicalSize = const Size(800, 600);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        home: ThreadSpikeScreen(
          source: source,
          random: random,
          pickDate: pickDate,
          pageSize: pageSize,
          radius: radius,
        ),
      ),
    );
    if (source.manual && answerFirstPage) source.completeNext();
    await tester.pump();
    await tester.pump();
    return tester.state<ThreadSpikeScreenState>(find.byType(ThreadSpikeScreen));
  }

  Rect viewportOf(WidgetTester tester) =>
      tester.getRect(find.byType(CustomScrollView));

  Rect rectOf(WidgetTester tester, int pk) =>
      tester.getRect(find.byKey(ValueKey<int>(pk)));

  bool inside(Rect viewport, Rect rect) =>
      rect.top >= viewport.top - 0.5 && rect.bottom <= viewport.bottom + 0.5;

  double highlightOf(WidgetTester tester, int pk) =>
      tester.widget<ColoredBox>(find.byKey(ValueKey('highlight-$pk'))).color.a;

  /// Jumps with an automatic source and lets the new layout settle.
  Future<void> jump(
    WidgetTester tester,
    ThreadSpikeScreenState state,
    int pk,
  ) async {
    final jumped = state.controller.jumpTo(pk);
    await tester.pump();
    expect(await jumped, isTrue);
    await tester.pump();
    await tester.pump();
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

  group('jump-to (P0-11)', () {
    testWidgets('a jump shows the target in the upper third, highlighted, '
        'and the highlight fades in about 1.5 s (R2, R6, AC1)', (tester) async {
      final state = await pumpThread(tester, FakeThreadSource(10000));
      await jump(tester, state, 5000);

      final viewport = viewportOf(tester);
      final target = rectOf(tester, 5000);
      expect(inside(viewport, target), isTrue, reason: '$target in $viewport');
      expect(target.top, closeTo(viewport.top + 0.3 * viewport.height, 0.5));
      expect(highlightOf(tester, 5000), greaterThan(0));
      expect(highlightOf(tester, 5001), 0, reason: 'only the target');

      await tester.pump(const Duration(milliseconds: 800));
      final halfway = highlightOf(tester, 5000);
      expect(halfway, greaterThan(0));
      await tester.pump(const Duration(milliseconds: 800));
      expect(highlightOf(tester, 5000), 0);
    });

    testWidgets('pages older twice and newer twice without moving the target '
        '(R3, AC2)', (tester) async {
      // Small pages, so that more load at once on both sides without
      // scrolling, while the target stays on screen.
      final source = FakeThreadSource(10000, manual: true);
      final state = await pumpThread(
        tester,
        source,
        pageSize: 5,
        radius: 5,
        answerFirstPage: false,
      );
      final jumped = state.controller.jumpTo(5000);
      source.completeNext(FakeRequest.around);
      expect(await jumped, isTrue);
      source.completeNext(FakeRequest.page); // asked before the jump: dropped
      await tester.pump();
      await tester.pump();
      final place = tester.getTopLeft(find.byKey(const ValueKey<int>(5000)));
      expect(inside(viewportOf(tester), rectOf(tester, 5000)), isTrue);

      var older = 0;
      var newer = 0;
      while (older < 2 || newer < 2) {
        final kinds = source.waitingKinds;
        final FakeRequest kind;
        if (older < 2 && kinds.contains(FakeRequest.page)) {
          kind = FakeRequest.page;
          older++;
        } else if (newer < 2 && kinds.contains(FakeRequest.newer)) {
          kind = FakeRequest.newer;
          newer++;
        } else {
          fail('no page to answer: $kinds');
        }
        source.completeNext(kind);
        await tester.pump();
        await tester.pump();
        expect(
          tester.getTopLeft(find.byKey(const ValueKey<int>(5000))),
          place,
          reason: 'after $older older and $newer newer pages',
        );
      }
      // The first older request came before the jump and was dropped.
      expect(source.requests.skip(1).take(2), [(4995, 5), (4990, 5)]);
      expect(source.newerRequests.take(2), [(5005, 5), (5010, 5)]);
      expect(state.controller.length, 11 + 20);
    });

    testWidgets('scrolling from a jump target to the newest message switches '
        'to the live layout without moving the bottom message (R4, AC3)', (
      tester,
    ) async {
      final source = FakeThreadSource(10000, manual: true);
      final state = await pumpThread(tester, source);
      final controller = state.controller;
      final jumped = controller.jumpTo(9800);
      source.completeNext(FakeRequest.around);
      expect(await jumped, isTrue);
      await tester.pump();
      await tester.pump();
      expect(controller.live, isFalse);
      expect(find.byKey(const ValueKey('scroll-latest')), findsOneWidget);

      bool hasNewest() => controller.newer.last.pk == 10000;
      bool atBottom() {
        final p = state.scrollController.position;
        return p.pixels <= p.minScrollExtent + 0.5;
      }

      // Scroll down, answering newer pages, until the newest message is at
      // the bottom and the screen has asked whether there is anything newer.
      for (var i = 0; i < 400; i++) {
        if (hasNewest() &&
            atBottom() &&
            source.waitingKinds.contains(FakeRequest.newer)) {
          break;
        }
        if (!hasNewest() && source.waitingKinds.contains(FakeRequest.newer)) {
          source.completeNext(FakeRequest.newer);
        }
        final p = state.scrollController.position;
        state.scrollController.jumpTo(
          math.max(p.minScrollExtent, p.pixels - 200),
        );
        await tester.pump();
        await tester.pump();
      }
      expect(hasNewest() && atBottom(), isTrue);
      expect(controller.live, isFalse);

      final viewport = viewportOf(tester);
      final bottom = rectOf(tester, 10000);
      expect(bottom.bottom, closeTo(viewport.bottom, 0.5));
      final before = bubblesOnScreen(tester);

      source.completeNext(FakeRequest.newer); // empty: nothing newer
      await tester.pump();
      await tester.pump();
      expect(controller.live, isTrue);
      expectSamePlaces(before, bubblesOnScreen(tester));
      expect(rectOf(tester, 10000), bottom);
      expect(find.byKey(const ValueKey('scroll-latest')), findsNothing);

      // Live as in P0-10: a new message shows at the bottom.
      await tester.tap(find.byKey(const ValueKey('add-message')));
      await tester.pump();
      await tester.pump();
      expect(rectOf(tester, 10001).bottom, closeTo(viewport.bottom, 0.5));
    });

    testWidgets('a jump near the newest message leaves no gap below it (R2)', (
      tester,
    ) async {
      final state = await pumpThread(tester, FakeThreadSource(10000));
      await jump(tester, state, 9999);
      final viewport = viewportOf(tester);
      expect(rectOf(tester, 10000).bottom, closeTo(viewport.bottom, 0.5));
      expect(inside(viewport, rectOf(tester, 9999)), isTrue);
      expect(highlightOf(tester, 9999), greaterThan(0));
    });

    testWidgets('a jump rebuilds the reversed view around the target: newer '
        'below the centre, older as the centre (R2, deviation)', (
      tester,
    ) async {
      final state = await pumpThread(tester, FakeThreadSource(10000));
      final firstKey = tester
          .widget<CustomScrollView>(find.byType(CustomScrollView))
          .key;
      await jump(tester, state, 5000);
      final view = tester.widget<CustomScrollView>(
        find.byType(CustomScrollView),
      );
      expect(view.key, isNot(firstKey), reason: 'a fresh layout');
      expect(view.reverse, isTrue);
      expect(view.anchor, 0);
      final [newer, older] = view.slivers;
      expect(view.center, older.key);
      expect(
        delegateOf(newer).findChildIndexCallback!(const ValueKey<int>(5000)),
        0,
      );
      expect(
        delegateOf(newer).findChildIndexCallback!(const ValueKey<int>(5001)),
        1,
      );
      expect(
        delegateOf(older).findChildIndexCallback!(const ValueKey<int>(4999)),
        0,
      );
      expect(
        delegateOf(older).findChildIndexCallback!(const ValueKey<int>(5000)),
        isNull,
      );
    });

    testWidgets('jump to a random message (R5)', (tester) async {
      final expected = 1 + math.Random(7).nextInt(10000);
      final state = await pumpThread(
        tester,
        FakeThreadSource(10000),
        random: math.Random(7),
      );
      await tester.tap(find.byKey(const ValueKey('jump-random')));
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(state.controller.target, expected);
      expect(inside(viewportOf(tester), rectOf(tester, expected)), isTrue);
    });

    testWidgets('tapping a quote jumps to the quoted message (R5)', (
      tester,
    ) async {
      final state = await pumpThread(
        tester,
        FakeThreadSource(10000, quotes: {9998: 9900}),
      );
      await tester.tap(find.byKey(const ValueKey('quote-9998')));
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(state.controller.target, 9900);
      expect(inside(viewportOf(tester), rectOf(tester, 9900)), isTrue);
      expect(highlightOf(tester, 9900), greaterThan(0));
    });

    testWidgets('jump to a date: the first message on or after local '
        'midnight (R5)', (tester) async {
      // A day in the middle of the fake chat (one message a minute).
      final middle = DateTime.fromMillisecondsSinceEpoch(
        (fakeEpoch + 5000 * 60) * 1000,
      );
      final day = DateTime(middle.year, middle.month, middle.day, 15, 30);
      final midnight =
          DateTime(day.year, day.month, day.day).millisecondsSinceEpoch ~/ 1000;
      final expected = ((midnight - fakeEpoch) / 60).ceil();
      DateTime? initial;
      final state = await pumpThread(
        tester,
        FakeThreadSource(10000),
        pickDate: (context, shown) async {
          initial = shown;
          return day;
        },
      );
      await tester.tap(find.byKey(const ValueKey('jump-date')));
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(initial, isNotNull);
      expect(state.controller.target, expected);
      expect(inside(viewportOf(tester), rectOf(tester, expected)), isTrue);
    });

    testWidgets('a date after the last message leaves the view alone and '
        'says so (R7)', (tester) async {
      final source = FakeThreadSource(10000);
      final state = await pumpThread(
        tester,
        source,
        pickDate: (context, shown) async => DateTime(2099),
      );
      final generation = state.controller.generation;
      final before = bubblesOnScreen(tester);
      await tester.tap(find.byKey(const ValueKey('jump-date')));
      await tester.pump();
      await tester.pump();
      expect(source.aroundRequests, isEmpty);
      expect(state.controller.generation, generation);
      expectSamePlaces(before, bubblesOnScreen(tester));
      expect(find.byKey(const ValueKey('no-messages-notice')), findsOneWidget);
    });

    testWidgets('the latest button reloads the newest page after a far jump '
        '(R5)', (tester) async {
      final source = FakeThreadSource(10000);
      final state = await pumpThread(tester, source);
      expect(find.byKey(const ValueKey('scroll-latest')), findsNothing);
      await jump(tester, state, 5000);
      await tester.tap(find.byKey(const ValueKey('scroll-latest')));
      await tester.pump();
      await tester.pump();
      await tester.pump();
      expect(state.controller.target, isNull);
      expect(state.controller.live, isTrue);
      expect(source.requests.last, (null, 50));
      expect(
        rectOf(tester, 10000).bottom,
        closeTo(viewportOf(tester).bottom, 0.5),
      );
      expect(find.byKey(const ValueKey('scroll-latest')), findsNothing);
    });

    testWidgets('when live and scrolled up, the latest button scrolls down '
        'without loading (R5)', (tester) async {
      final source = FakeThreadSource(10000);
      final state = await pumpThread(tester, source);
      state.scrollController.jumpTo(1500);
      await tester.pump();
      expect(find.byKey(const ValueKey('scroll-latest')), findsOneWidget);
      final requests = source.requests.length;
      await tester.tap(find.byKey(const ValueKey('scroll-latest')));
      await tester.pumpAndSettle();
      expect(source.requests, hasLength(requests));
      expect(state.scrollController.position.pixels, 0);
      expect(find.byKey(const ValueKey('scroll-latest')), findsNothing);
    });

    test('no positioned-list package (R8, AC5)', () {
      for (final file in ['pubspec.yaml', 'pubspec.lock']) {
        final text = File(file).readAsStringSync();
        expect(
          text,
          isNot(contains('scrollable_positioned_list')),
          reason: file,
        );
        expect(text, isNot(contains('super_sliver_list')), reason: file);
      }
    });
  });
}
