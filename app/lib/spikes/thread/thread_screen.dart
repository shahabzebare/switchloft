import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../../src/rust/api/spike.dart';
import 'bubbles.dart';
import 'frame_report.dart';
import 'jump_scroll_controller.dart';
import 'selection/thread_selection.dart';
import 'thread_controller.dart';
import 'thread_source.dart';

// Spike code (P0-10 #11, P0-11 #12). #73 turns this into the production
// thread.

/// Asks the user for a day, starting at [initial]. Null when cancelled.
typedef DatePicker = Future<DateTime?> Function(
  BuildContext context,
  DateTime initial,
);

/// The Material date picker, from 2009 (WhatsApp's first year) to the end of
/// next year.
Future<DateTime?> pickDateWithMaterial(BuildContext context, DateTime initial) {
  final first = DateTime(2009);
  final last = DateTime(DateTime.now().year + 1, 12, 31);
  return showDatePicker(
    context: context,
    initialDate: initial.isBefore(first)
        ? first
        : (initial.isAfter(last) ? last : initial),
    firstDate: first,
    lastDate: last,
  );
}

/// The thread spike: a reversed `CustomScrollView` with two `SliverList`s
/// around a centre key (plan §5.4). It pages older messages in near the top,
/// newer ones near the bottom after a jump, and jumps to any message or date
/// by laying the thread out afresh around the target.
class ThreadSpikeScreen extends StatefulWidget {
  const ThreadSpikeScreen({
    super.key,
    required this.source,
    this.launchLink = launchLinkExternally,
    this.random,
    this.pickDate,
    this.pageSize = 50,
    this.radius = 50,
    this.selectionMode = SelectionMode.perBubble,
  });

  final ThreadSource source;
  final LinkLauncher launchLink;

  /// Picks the message for "jump to a random message". Tests seed it.
  final math.Random? random;

  /// Asks for the day to jump to. Defaults to [pickDateWithMaterial].
  final DatePicker? pickDate;

  /// Messages per page (R3).
  final int pageSize;

  /// Messages loaded on each side of a jump target (P0-11 R1).
  final int radius;

  /// How text is selected when the screen opens (P0-12 R1). The toolbar
  /// toggles it. Per bubble by default: selection across bubbles drops
  /// text from mixed Arabic and English messages (P0-12 R5, see
  /// docs/spikes/P0-12-selection.md).
  final SelectionMode selectionMode;

  @override
  State<ThreadSpikeScreen> createState() => ThreadSpikeScreenState();
}

/// Public so tests and the measurement runs can reach the controllers.
class ThreadSpikeScreenState extends State<ThreadSpikeScreen>
    with SingleTickerProviderStateMixin {
  late final ThreadController controller;
  JumpScrollController _scroll = JumpScrollController();

  /// The scroll controller of the thread on screen. A jump replaces it.
  ScrollController get scrollController => _scroll;

  /// Load the next page when less than this many viewports of content are
  /// left beyond the visible area, in either direction (R3).
  static const double pageAhead = 1.5;

  /// After a jump, the target's top edge sits this far down the viewport
  /// (P0-11 R2), unless there is too little below it to fill the rest.
  static const double jumpAnchor = 0.3;

  /// How long the jump target's highlight takes to fade (P0-11 R6).
  static const Duration highlightDuration = Duration(milliseconds: 1500);

  /// The centre sliver: [ThreadController.older].
  static const Key _centreKey = ValueKey('history');

  late final AnimationController _highlight = AnimationController(
    vsync: this,
    duration: highlightDuration,
  );

  /// Run backwards from 1 to 0, so the highlight holds, then fades.
  late final Animation<double> _highlightStrength = CurvedAnimation(
    parent: _highlight,
    curve: Curves.easeOut,
  );

  late final math.Random _random = widget.random ?? math.Random();
  late SelectionMode _selectionMode = widget.selectionMode;

  /// How text is selected now (P0-12 R1).
  SelectionMode get selectionMode => _selectionMode;
  int _generation = 0;
  bool _atBottom = true;
  int _added = 0;
  bool _measuring = false;

  @override
  void initState() {
    super.initState();
    controller = ThreadController(
      widget.source,
      pageSize: widget.pageSize,
      radius: widget.radius,
    )..addListener(_onMessages);
    _scroll.addListener(_onScroll);
    unawaited(controller.loadOlder());
  }

  @override
  void dispose() {
    controller
      ..removeListener(_onMessages)
      ..dispose();
    _scroll.dispose();
    _highlight.dispose();
    super.dispose();
  }

  void _onMessages() {
    if (controller.generation != _generation) _startLayout();
    setState(() {});
    // A page may not fill the screen: check again once it is laid out.
    SchedulerBinding.instance.addPostFrameCallback((_) => _onScroll());
  }

  /// The lists were replaced (a jump, or back to the newest page): the
  /// build gives the scroll view a new key and this new controller, so the
  /// thread is laid out afresh (P0-11 R2).
  void _startLayout() {
    _generation = controller.generation;
    final jumped = controller.target != null;
    _replaceScroll(jumped ? (height) => -(1 - jumpAnchor) * height : null);
    if (jumped) {
      unawaited(_highlight.reverse(from: 1));
    } else {
      _highlight.value = 0;
    }
  }

  /// Gives the next thread view a new scroll controller that starts at
  /// [startAt] of the viewport height, or at the bottom.
  void _replaceScroll(double Function(double)? startAt) {
    final old = _scroll..removeListener(_onScroll);
    _scroll = JumpScrollController(startAt: startAt)..addListener(_onScroll);
    // The old view lets go of it when the new one replaces it.
    SchedulerBinding.instance.addPostFrameCallback((_) => old.dispose());
  }

  /// P0-12 R1: switches between selection across bubbles and selection per
  /// bubble. The thread is built afresh, at the same scroll offset: moving
  /// the lazy list out from under a `SelectionArea` (with a `GlobalKey`)
  /// crashes in Flutter's `_SelectionKeepAliveState.remove`.
  void _toggleSelectionMode() {
    final offset = _scroll.hasClients ? _scroll.position.pixels : null;
    setState(() {
      _selectionMode = switch (_selectionMode) {
        SelectionMode.area => SelectionMode.perBubble,
        SelectionMode.perBubble => SelectionMode.area,
      };
      _replaceScroll(offset == null ? null : (_) => offset);
    });
  }

  void _onScroll() {
    if (!mounted || !_scroll.hasClients) return;
    final position = _scroll.position;
    if (!position.hasContentDimensions || !position.hasViewportDimension) {
      return;
    }
    final atBottom = position.pixels <= position.minScrollExtent + 1;
    if (atBottom != _atBottom) setState(() => _atBottom = atBottom);
    _maybeLoad(position);
  }

  /// Loads the next page on a side where less than [pageAhead] viewports
  /// of content are left (R3).
  void _maybeLoad(ScrollPosition position) {
    if (controller.error != null) return;
    final ahead = pageAhead * position.viewportDimension;
    if (!controller.reachedOldest &&
        !controller.loadingOlder &&
        position.maxScrollExtent - position.pixels < ahead) {
      unawaited(controller.loadOlder());
    }
    if (!controller.reachedNewest &&
        !controller.loadingNewer &&
        position.pixels - position.minScrollExtent < ahead) {
      unawaited(controller.loadNewer());
    }
  }

  /// P0-10 R5: a new message shows at the bottom. It goes at the end of the
  /// sliver below the centre, so no item changes index and nothing on screen
  /// moves. If the list was at the bottom, it then scrolls to the new bottom,
  /// so the message is in view.
  void _addMessage() {
    final atBottom =
        !_scroll.hasClients ||
        _scroll.position.pixels <= _scroll.position.minScrollExtent + 1;
    _added++;
    controller.addMessage('New message $_added, *from the debug button*');
    if (!atBottom) return;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted && _scroll.hasClients) {
        _scroll.jumpTo(_scroll.position.minScrollExtent);
      }
    });
  }

  /// P0-11 R5: jumps to a random message of the chat.
  Future<void> jumpToRandom() async {
    final int count;
    try {
      count = await widget.source.messageCount();
    } catch (error) {
      _notify('Could not jump: $error');
      return;
    }
    if (count < 1 || !mounted) return;
    await controller.jumpTo(1 + _random.nextInt(count));
  }

  /// P0-11 R5, R7: jumps to the first message on or after local midnight of
  /// [day], or stays and says so when every message is older.
  Future<void> jumpToDay(DateTime day) async {
    final midnight = DateTime(day.year, day.month, day.day);
    final int? pk;
    try {
      pk = await widget.source.firstPkOnOrAfter(
        midnight.millisecondsSinceEpoch ~/ 1000,
      );
    } catch (error) {
      _notify('Could not jump: $error');
      return;
    }
    if (!mounted) return;
    if (pk == null) {
      _notify(
        'No messages on or after ${_formatDay(midnight)}',
        key: const ValueKey('no-messages-notice'),
      );
      return;
    }
    await controller.jumpTo(pk);
  }

  Future<void> _pickDayAndJump() async {
    final shown = controller.target != null
        ? controller.newer.firstOrNull
        : (controller.newer.lastOrNull ?? controller.older.firstOrNull);
    final initial = shown == null
        ? DateTime.now()
        : DateTime.fromMillisecondsSinceEpoch(shown.ts * 1000);
    final day = await (widget.pickDate ?? pickDateWithMaterial)(
      context,
      initial,
    );
    if (day == null || !mounted) return;
    await jumpToDay(day);
  }

  /// P0-11 R5: when the newest message is loaded, scrolls down to it.
  /// Otherwise loads the newest page, in the live layout.
  Future<void> scrollToLatest() async {
    if (!controller.live) {
      await controller.showLatest();
      return;
    }
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    final distance = position.pixels - position.minScrollExtent;
    if (distance > 5 * position.viewportDimension) {
      _scroll.jumpTo(position.minScrollExtent);
    } else {
      await _scroll.animateTo(
        position.minScrollExtent,
        duration: const Duration(milliseconds: 300),
        curve: Curves.easeOutCubic,
      );
    }
  }

  void _notify(String text, {Key? key}) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        key: key,
        content: Text(text),
        duration: const Duration(seconds: 3),
      ),
    );
  }

  static String _formatDay(DateTime day) {
    String two(int n) => n.toString().padLeft(2, '0');
    return '${day.year}-${two(day.month)}-${two(day.day)}';
  }

  /// P0-10 R11: scrolls by itself to the oldest message (loading pages on
  /// the way) and then to the newest, while collecting the engine's frame
  /// timings.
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
        final position = _scroll.position;
        return controller.error != null ||
            (controller.reachedOldest &&
                position.pixels >= position.maxScrollExtent - 1);
      });
      await _scrollEachFrame(-step, () {
        final position = _scroll.position;
        return controller.error != null ||
            (controller.reachedNewest &&
                position.pixels <= position.minScrollExtent + 1);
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
  /// [done]. At an end it waits for the next page.
  Future<void> _scrollEachFrame(double step, bool Function() done) {
    final finished = Completer<void>();
    void onFrame(Duration _) {
      if (!mounted || !_scroll.hasClients || done()) {
        finished.complete();
        return;
      }
      final position = _scroll.position;
      final target = (position.pixels + step).clamp(
        position.minScrollExtent,
        position.maxScrollExtent,
      );
      if (target != position.pixels) {
        _scroll.jumpTo(target);
      } else {
        _maybeLoad(position); // at an end, waiting for a page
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
    final showLatest = !controller.live || !_atBottom;
    return Scaffold(
      appBar: AppBar(
        title: Text('Thread spike · ${controller.length} loaded'),
        actions: [
          IconButton(
            key: const ValueKey('jump-random'),
            tooltip: 'Jump to a random message',
            icon: const Icon(Icons.shuffle),
            onPressed: () => unawaited(jumpToRandom()),
          ),
          IconButton(
            key: const ValueKey('jump-date'),
            tooltip: 'Jump to a date',
            icon: const Icon(Icons.event),
            onPressed: () => unawaited(_pickDayAndJump()),
          ),
          IconButton(
            key: const ValueKey('add-message'),
            tooltip: 'Add a message (debug)',
            icon: const Icon(Icons.add_comment_outlined),
            onPressed: controller.canAddMessage ? _addMessage : null,
          ),
          IconButton(
            key: const ValueKey('selection-mode'),
            tooltip: switch (_selectionMode) {
              SelectionMode.area => 'Switch to selection per bubble',
              SelectionMode.perBubble => 'Switch to selection across bubbles',
            },
            icon: Icon(switch (_selectionMode) {
              SelectionMode.area => Icons.select_all,
              SelectionMode.perBubble => Icons.crop_square,
            }),
            onPressed: _toggleSelectionMode,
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
              child: Stack(
                children: [
                  Positioned.fill(
                    child: ThreadSelection(
                      mode: _selectionMode,
                      child: _thread(),
                    ),
                  ),
                  // In the body rather than the Scaffold's FAB slot, so it
                  // comes and goes without an animation.
                  if (showLatest)
                    PositionedDirectional(
                      end: 16,
                      bottom: 16,
                      child: FloatingActionButton.small(
                        key: const ValueKey('scroll-latest'),
                        heroTag: null,
                        tooltip: 'Scroll to the latest message',
                        onPressed: () => unawaited(scrollToLatest()),
                        child: const Icon(Icons.keyboard_double_arrow_down),
                      ),
                    ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _thread() => LayoutBuilder(
    builder: (context, constraints) {
      final maxWidth = math.min(constraints.maxWidth * 0.72, 480.0);
      final target = controller.target;
      Widget bubble(SpikeMessageDto message) => MessageBubble(
        key: ValueKey<int>(message.pk),
        message: message,
        maxWidth: maxWidth,
        launchLink: widget.launchLink,
        highlight: message.pk == target ? _highlightStrength : null,
        onQuoteTap: (pk) => unawaited(controller.jumpTo(pk)),
      );
      final older = controller.older;
      final newer = controller.newer;
      // Two slivers around a centre (plan §5.4), so that no item ever
      // changes index:
      // - the centre: older messages, newest first, with older pages
      //   appended at the end (growing up);
      // - below it: newer messages, oldest first, with newer pages and new
      //   messages appended at the end (growing down).
      // When the screen opens, the centre is the newest page and nothing is
      // below it. After a jump, the target is the first message below the
      // centre, so the live layout and the jump layout are the same shape
      // (P0-11 R4).
      return CustomScrollView(
        key: ValueKey('thread-${controller.generation}'),
        controller: _scroll,
        reverse: true,
        center: _centreKey,
        slivers: [
          SliverList.builder(
            itemCount: newer.length,
            findChildIndexCallback: (key) => key is ValueKey<int>
                ? controller.newerIndexOf(key.value)
                : null,
            itemBuilder: (context, i) => bubble(newer[i]),
          ),
          SliverList.builder(
            key: _centreKey,
            itemCount: older.length,
            findChildIndexCallback: (key) => key is ValueKey<int>
                ? controller.olderIndexOf(key.value)
                : null,
            itemBuilder: (context, i) => bubble(older[i]),
          ),
        ],
      );
    },
  );
}
