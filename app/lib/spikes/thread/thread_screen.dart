import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../../src/rust/api/spike.dart';
import 'bubbles.dart';
import 'frame_report.dart';
import 'thread_controller.dart';
import 'thread_source.dart';

// Spike code (P0-10, #11). #73 turns this into the production thread.

/// Asks the user for a day, starting at [initial]. Null when cancelled.
typedef DatePicker = Future<DateTime?> Function(
  BuildContext context,
  DateTime initial,
);

/// The thread spike: one reversed `SliverList` over the loaded messages
/// (plan §5.4), paging older messages in as the top comes near.
class ThreadSpikeScreen extends StatefulWidget {
  const ThreadSpikeScreen({
    super.key,
    required this.source,
    this.launchLink = launchLinkExternally,
    this.random,
    this.pickDate,
    this.pageSize = 50,
    this.radius = 50,
  });

  final ThreadSource source;
  final LinkLauncher launchLink;

  /// Picks the message for "jump to a random message". Tests seed it.
  final math.Random? random;

  /// Asks for the day to jump to. Defaults to the Material date picker.
  final DatePicker? pickDate;

  /// Messages per page, and on each side of a jump target.
  final int pageSize;
  final int radius;

  @override
  State<ThreadSpikeScreen> createState() => ThreadSpikeScreenState();
}

/// Public so tests and the measurement run can reach the controllers.
class ThreadSpikeScreenState extends State<ThreadSpikeScreen> {
  late final ThreadController controller;
  final ScrollController scrollController = ScrollController();

  /// Load the next page when less than this many viewports of content are
  /// left above the visible area (R3).
  static const double pageAhead = 1.5;

  int _added = 0;
  bool _measuring = false;

  /// The centre sliver: the loaded history.
  static const Key _historyKey = ValueKey('history');

  @override
  void initState() {
    super.initState();
    controller = ThreadController(
      widget.source,
      pageSize: widget.pageSize,
      radius: widget.radius,
    )..addListener(_onMessages);
    scrollController.addListener(_maybeLoadOlder);
    unawaited(controller.loadOlder());
  }

  @override
  void dispose() {
    controller
      ..removeListener(_onMessages)
      ..dispose();
    scrollController.dispose();
    super.dispose();
  }

  void _onMessages() {
    setState(() {});
    // A page may not fill the screen: check again once it is laid out.
    SchedulerBinding.instance.addPostFrameCallback((_) => _maybeLoadOlder());
  }

  void _maybeLoadOlder() {
    if (!mounted || !scrollController.hasClients) return;
    if (controller.loading ||
        controller.reachedOldest ||
        controller.error != null) {
      return;
    }
    final position = scrollController.position;
    final above = position.maxScrollExtent - position.pixels;
    if (above < pageAhead * position.viewportDimension) {
      unawaited(controller.loadOlder());
    }
  }

  /// R5: a new message shows at the bottom. It goes at the end of the
  /// sliver below the centre, so no item changes index and nothing on screen
  /// moves. If the list was at the bottom, it then scrolls to the new bottom,
  /// so the message is in view.
  void _addMessage() {
    final atBottom =
        !scrollController.hasClients ||
        scrollController.position.pixels <=
            scrollController.position.minScrollExtent + 1;
    _added++;
    controller.addMessage('New message $_added, *from the debug button*');
    if (!atBottom) return;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted && scrollController.hasClients) {
        scrollController.jumpTo(scrollController.position.minScrollExtent);
      }
    });
  }

  /// R11: scrolls by itself from the newest message to the oldest (loading
  /// pages on the way) and back, while collecting the engine's frame timings.
  ///
  /// It moves the same distance every frame, [pixelsPerSecond] divided by
  /// the display's refresh rate, so each frame does the work of smooth
  /// scrolling at that speed even if the system draws fewer frames (a hidden
  /// window, for example). [FrameReport.frames] over the run time tells how
  /// many frames were actually drawn.
  Future<FrameReport> runAutoScroll({double pixelsPerSecond = 6000}) async {
    final refreshRate = View.of(context).display.refreshRate;
    final step = pixelsPerSecond / (refreshRate > 0 ? refreshRate : 60);
    final timings = <FrameTiming>[];
    void collect(List<FrameTiming> batch) => timings.addAll(batch);
    SchedulerBinding.instance.addTimingsCallback(collect);
    setState(() => _measuring = true);
    try {
      await _scrollEachFrame(step, () {
        final position = scrollController.position;
        return controller.error != null ||
            (controller.reachedOldest &&
                position.pixels >= position.maxScrollExtent - 1);
      });
      await _scrollEachFrame(-step, () {
        final position = scrollController.position;
        return position.pixels <= position.minScrollExtent + 1;
      });
      // Timings arrive in batches; wait for the last one.
      await Future<void>.delayed(const Duration(milliseconds: 500));
    } finally {
      SchedulerBinding.instance.removeTimingsCallback(collect);
      if (mounted) setState(() => _measuring = false);
    }
    return FrameReport.fromTimings(timings);
  }

  /// Moves the list by [step] pixels at the start of every frame until
  /// [done]. At the top it waits for the next page.
  Future<void> _scrollEachFrame(double step, bool Function() done) {
    final finished = Completer<void>();
    void onFrame(Duration _) {
      if (!mounted || !scrollController.hasClients || done()) {
        finished.complete();
        return;
      }
      final position = scrollController.position;
      final target = (position.pixels + step).clamp(
        position.minScrollExtent,
        position.maxScrollExtent,
      );
      if (target != position.pixels) {
        scrollController.jumpTo(target);
      } else {
        _maybeLoadOlder(); // at the top, waiting for a page
      }
      SchedulerBinding.instance.scheduleFrameCallback(onFrame);
    }

    SchedulerBinding.instance.scheduleFrameCallback(onFrame);
    return finished.future;
  }

  Future<void> _measureAndShow() async {
    final refreshRate = View.of(context).display.refreshRate;
    final watch = Stopwatch()..start();
    final report = await runAutoScroll();
    final seconds = watch.elapsedMilliseconds / 1000;
    final markdown = report.toMarkdown(refreshRate: refreshRate);
    final fps = (report.frames / seconds).toStringAsFixed(1);
    debugPrint(
      'P0-10 frame timings (${refreshRate.round()} Hz, $fps frames/s drawn):'
      '\n$markdown',
    );
    if (!mounted) return;
    await showDialog<void>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Frame timings'),
        content: SelectableText(
          markdown,
          style: const TextStyle(fontFamily: 'JetBrainsMono', fontSize: 12),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final error = controller.error;
    return Scaffold(
      appBar: AppBar(
        title: Text('Thread spike · ${controller.length} loaded'),
        actions: [
          IconButton(
            key: const ValueKey('add-message'),
            tooltip: 'Add a message (debug)',
            icon: const Icon(Icons.add_comment_outlined),
            onPressed: controller.canAddMessage ? _addMessage : null,
          ),
          IconButton(
            key: const ValueKey('auto-scroll'),
            tooltip: 'Scroll to the oldest and back, and measure frames',
            icon: const Icon(Icons.speed),
            onPressed: _measuring ? null : _measureAndShow,
          ),
        ],
        // Always 2 px, so the list's viewport never changes size.
        bottom: PreferredSize(
          preferredSize: const Size.fromHeight(2),
          child: controller.loading
              ? const LinearProgressIndicator(minHeight: 2)
              : const SizedBox(height: 2),
        ),
      ),
      body: ColoredBox(
        color: SpikeColors.background(theme.brightness),
        child: Column(
          children: [
            if (error != null)
              MaterialBanner(
                key: const ValueKey('thread-error'),
                content: Text('Could not load messages: $error'),
                actions: [
                  TextButton(
                    key: const ValueKey('thread-retry'),
                    onPressed: () => unawaited(controller.retry()),
                    child: const Text('Retry'),
                  ),
                ],
              ),
            Expanded(
              child: LayoutBuilder(
                builder: (context, constraints) {
                  final maxWidth = math.min(constraints.maxWidth * 0.72, 480.0);
                  Widget bubble(SpikeMessageDto message) => MessageBubble(
                    key: ValueKey<int>(message.pk),
                    message: message,
                    maxWidth: maxWidth,
                    launchLink: widget.launchLink,
                  );
                  final older = controller.older;
                  final newer = controller.newer;
                  // Two slivers around a centre (plan §5.4), so that no item
                  // ever changes index: older messages (newest first, older
                  // pages appended at the end, growing up) and, below the
                  // centre, newer ones (oldest first, appended at the end,
                  // growing down).
                  return CustomScrollView(
                    controller: scrollController,
                    reverse: true,
                    center: _historyKey,
                    slivers: [
                      SliverList.builder(
                        itemCount: newer.length,
                        findChildIndexCallback: (key) => key is ValueKey<int>
                            ? controller.newerIndexOf(key.value)
                            : null,
                        itemBuilder: (context, i) => bubble(newer[i]),
                      ),
                      SliverList.builder(
                        key: _historyKey,
                        itemCount: older.length,
                        findChildIndexCallback: (key) => key is ValueKey<int>
                            ? controller.olderIndexOf(key.value)
                            : null,
                        itemBuilder: (context, i) => bubble(older[i]),
                      ),
                    ],
                  );
                },
              ),
            ),
          ],
        ),
      ),
    );
  }
}
