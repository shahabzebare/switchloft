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

/// The thread spike: one reversed `SliverList` over the loaded messages
/// (plan §5.4), paging older messages in as the top comes near.
class ThreadSpikeScreen extends StatefulWidget {
  const ThreadSpikeScreen({
    super.key,
    required this.source,
    this.launchLink = launchLinkExternally,
  });

  final ThreadSource source;
  final LinkLauncher launchLink;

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
    controller = ThreadController(widget.source)..addListener(_onMessages);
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
  Future<FrameReport> runAutoScroll({double pixelsPerSecond = 6000}) async {
    final timings = <FrameTiming>[];
    void collect(List<FrameTiming> batch) => timings.addAll(batch);
    SchedulerBinding.instance.addTimingsCallback(collect);
    setState(() => _measuring = true);
    try {
      await _scrollToOldest(pixelsPerSecond);
      await _scrollToNewest(pixelsPerSecond);
      // Timings arrive in batches; wait for the last one.
      await Future<void>.delayed(const Duration(milliseconds: 500));
    } finally {
      SchedulerBinding.instance.removeTimingsCallback(collect);
      if (mounted) setState(() => _measuring = false);
    }
    return FrameReport.fromTimings(timings);
  }

  static const double _chunk = 3000;

  Future<void> _scrollBy(double distance, double pixelsPerSecond) {
    final position = scrollController.position;
    final target = (position.pixels + distance).clamp(
      position.minScrollExtent,
      position.maxScrollExtent,
    );
    final micros = ((target - position.pixels).abs() / pixelsPerSecond * 1e6)
        .round();
    if (micros < 1000) {
      scrollController.jumpTo(target);
      return Future.value();
    }
    return scrollController.animateTo(
      target,
      duration: Duration(microseconds: micros),
      curve: Curves.linear,
    );
  }

  Future<void> _scrollToOldest(double pixelsPerSecond) async {
    while (mounted && controller.error == null) {
      final position = scrollController.position;
      if (position.pixels >= position.maxScrollExtent - 1) {
        if (controller.reachedOldest) return;
        // Waiting for the next page at the very top.
        _maybeLoadOlder();
        await Future<void>.delayed(const Duration(milliseconds: 16));
        continue;
      }
      await _scrollBy(_chunk, pixelsPerSecond);
    }
  }

  Future<void> _scrollToNewest(double pixelsPerSecond) async {
    while (mounted) {
      final position = scrollController.position;
      if (position.pixels <= position.minScrollExtent + 1) return;
      await _scrollBy(-_chunk, pixelsPerSecond);
    }
  }

  Future<void> _measureAndShow() async {
    final refreshRate = View.of(context).display.refreshRate;
    final report = await runAutoScroll();
    final markdown = report.toMarkdown(refreshRate: refreshRate);
    debugPrint('P0-10 frame timings (${refreshRate.round()} Hz):\n$markdown');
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
    final messages = controller.messages;
    final error = controller.error;
    return Scaffold(
      appBar: AppBar(
        title: Text('Thread spike · ${messages.length} loaded'),
        actions: [
          IconButton(
            key: const ValueKey('add-message'),
            tooltip: 'Add a message (debug)',
            icon: const Icon(Icons.add_comment_outlined),
            onPressed: _addMessage,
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
                  final newCount = controller.newCount;
                  // Two slivers around a centre (plan §5.4), so that no item
                  // ever changes index: the history (newest first, older
                  // pages appended at the end, growing up) and, below the
                  // centre, messages added since the screen opened (oldest
                  // first, new ones appended at the end, growing down).
                  return CustomScrollView(
                    controller: scrollController,
                    reverse: true,
                    center: _historyKey,
                    slivers: [
                      SliverList.builder(
                        itemCount: newCount,
                        findChildIndexCallback: (key) {
                          final index = key is ValueKey<int>
                              ? controller.indexOfPk(key.value)
                              : null;
                          return index != null && index < newCount
                              ? newCount - 1 - index
                              : null;
                        },
                        itemBuilder: (context, i) =>
                            bubble(messages[newCount - 1 - i]),
                      ),
                      SliverList.builder(
                        key: _historyKey,
                        itemCount: messages.length - newCount,
                        findChildIndexCallback: (key) {
                          final index = key is ValueKey<int>
                              ? controller.indexOfPk(key.value)
                              : null;
                          return index != null && index >= newCount
                              ? index - newCount
                              : null;
                        },
                        itemBuilder: (context, i) =>
                            bubble(messages[newCount + i]),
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
