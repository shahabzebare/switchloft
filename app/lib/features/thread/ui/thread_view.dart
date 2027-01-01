import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../state/message_window.dart';
import '../state/thread_clock.dart';
import '../state/thread_controller.dart';
import '../state/window_focus.dart';
import 'bubbles/system_line.dart';
import 'bubbles/text_bubble.dart';
import 'date_separator.dart';
import 'jump_to_date.dart';
import 'scroll_to_bottom_button.dart';
import 'thread_scroll_controller.dart';

/// Pages load when less than this many screens of content are left beyond
/// the visible area, in either direction (spec M3-10, R2).
const double kPageAheadScreens = 1;

/// After a jump, the target's top edge sits this far down the viewport, as
/// a part of its height, unless there is too little below it.
const double kJumpAnchor = 0.3;

/// The widest a bubble's content gets, as a part of the thread's width…
const double kBubbleWidthFactor = 0.72;

/// …and at most this many pixels.
const double kBubbleMaxWidth = 480;

/// When the newest message is farther than this many screens, the button
/// jumps there rather than scrolling.
const double kScrollToBottomJumpScreens = 5;

/// How long the button's scroll to the newest message takes.
const Duration kScrollToBottomDuration = Duration(milliseconds: 300);

/// The scroll offset within which the view counts as at its bottom.
const double _bottomSlack = 1;

/// A chat's thread (spec M3-10, R1, plan §5.4): a
/// `CustomScrollView(reverse: true)` with two [SliverList.builder]s around a
/// centre, their items keyed by the message's row id, never a positioned
/// list. The centre sliver holds what is above the anchor, newest first,
/// growing up; the one before it what is below, oldest first, growing down.
/// Pages, new messages and separators go at the far end of one of them, so
/// nothing that shows moves (R2, R6).
///
/// It pages as the user nears an end, tells the controller what shows so it
/// can keep 600 messages (R9), lays a jump or a new window out afresh, and
/// tells the core which chat shows while it is on screen (R7).
class ThreadView extends ConsumerStatefulWidget {
  /// The thread of [chat].
  const ThreadView({
    super.key,
    required this.chat,
    this.group = false,
    this.launchLink = launchLinkExternally,
  });

  /// The chat.
  final ChatRef chat;

  /// Whether it is a group: received messages show their sender.
  final bool group;

  /// Opens a tapped link.
  final LinkLauncher launchLink;

  @override
  ConsumerState<ThreadView> createState() => _ThreadViewState();
}

class _ThreadViewState extends ConsumerState<ThreadView> {
  final ThreadScrollController _scroll = ThreadScrollController();
  late final WindowFocus _focus;

  /// The slivers' keys: new ones for each layout laid out afresh, so their
  /// children are laid out from the new centre.
  GlobalKey _olderKey = GlobalKey(debugLabel: 'older');
  GlobalKey _newerKey = GlobalKey(debugLabel: 'newer');

  bool _atBottom = true;
  bool _reportScheduled = false;

  /// The layout the last build laid out.
  ThreadLayout? _builtLayout;

  ThreadControllerProvider get _provider =>
      threadControllerProvider(widget.chat);

  ThreadController get _controller => ref.read(_provider.notifier);

  @override
  void initState() {
    super.initState();
    _focus = ref.read(windowFocusProvider.notifier);
    final chat = widget.chat;
    // Not in the widget's life cycle: providers change after it.
    scheduleMicrotask(() => _focus.focus(chat));
    _scroll.addListener(_onScroll);
  }

  @override
  void dispose() {
    final (focus, chat) = (_focus, widget.chat);
    scheduleMicrotask(() => focus.unfocus(chat));
    _scroll
      ..removeListener(_onScroll)
      ..dispose();
    super.dispose();
  }

  /// The state changed: what the next layout has to do with the scroll
  /// position, set before the build that changes the slivers.
  void _onState(ThreadState? before, ThreadState now) {
    if (before == null) return;
    if (now.generation != before.generation) {
      _newKeys();
      _scroll.placeAt(switch (now.placement) {
        ThreadPlacement.bottom => (_) => double.negativeInfinity,
        ThreadPlacement.jump => (viewport) => -(1 - kJumpAnchor) * viewport,
      });
      _atBottom = now.placement == ThreadPlacement.bottom;
    } else if (now.anchorVersion != before.anchorVersion) {
      _newKeys();
      _scroll.shiftBy(now.anchorShift);
    }
    if (now.liveVersion != before.liveVersion && _atBottom && now.live) {
      _scroll.stickToBottom();
    }
    _scheduleReport();
  }

  void _newKeys() {
    _olderKey = GlobalKey(debugLabel: 'older');
    _newerKey = GlobalKey(debugLabel: 'newer');
  }

  void _onScroll() {
    _check(userScroll: true);
    _scheduleReport();
  }

  /// Loads a page on a side where less than [kPageAheadScreens] of content
  /// is left, and notes whether the view is at its bottom.
  void _check({bool userScroll = false}) {
    if (!mounted || !_scroll.hasClients) return;
    final position = _scroll.position;
    if (!position.hasContentDimensions || !position.hasViewportDimension) {
      return;
    }
    final atBottom = position.pixels <= position.minScrollExtent + _bottomSlack;
    if (atBottom != _atBottom) setState(() => _atBottom = atBottom);
    final ahead = kPageAheadScreens * position.viewportDimension;
    if (position.maxScrollExtent - position.pixels < ahead) {
      unawaited(_controller.loadOlder(force: userScroll));
    }
    if (position.pixels - position.minScrollExtent < ahead) {
      unawaited(_controller.loadNewer());
    }
  }

  /// After the next layout: tells the controller what shows (R9), and
  /// checks the ends again, as a page may not fill the screen.
  void _scheduleReport() {
    if (_reportScheduled) return;
    _reportScheduled = true;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      _reportScheduled = false;
      if (!mounted) return;
      // What shows first: the controller pages by it.
      final viewport = _viewport();
      if (viewport != null) _controller.viewportChanged(viewport);
      _check();
    });
    SchedulerBinding.instance.ensureVisualUpdate();
  }

  /// What shows now, from the slivers' children as they were laid out.
  ThreadViewport? _viewport() {
    final layout = ref.read(_provider).layout;
    final shown = <({int pk, int index, bool older, double shift})>[];
    for (final (key, entries, older) in [
      (_newerKey, layout.newer, false),
      (_olderKey, layout.older, true),
    ]) {
      final sliver = key.currentContext?.findRenderObject();
      if (sliver is! RenderSliverMultiBoxAdaptor) continue;
      final geometry = sliver.geometry;
      if (geometry == null || geometry.paintExtent <= 0) continue;
      final from = sliver.constraints.scrollOffset;
      final to = from + geometry.paintExtent;
      for (var child = sliver.firstChild; child != null;) {
        final offset = sliver.childScrollOffset(child);
        final index = sliver.indexOf(child);
        // The thread scrolls vertically: a child's extent is its height.
        final extent = child.size.height;
        if (offset != null &&
            index < entries.length &&
            !ThreadLayout.isDay(entries[index]) &&
            offset + extent > from &&
            offset < to) {
          shown.add((
            pk: entries[index],
            index: index,
            older: older,
            // The shift that keeps this message where it is once it is the
            // first below a new centre: see MessageWindow.trim.
            shift: older ? -(offset + extent) : offset,
          ));
        }
        child = sliver.childAfter(child);
      }
    }
    if (shown.isEmpty) return null;
    // Oldest first: the older sliver from its far end, then the newer one.
    shown.sort((a, b) {
      if (a.older != b.older) return a.older ? -1 : 1;
      return a.older ? b.index.compareTo(a.index) : a.index.compareTo(b.index);
    });
    final newer = shown.where((s) => !s.older).firstOrNull;
    final anchor = newer ?? shown.lastWhere((s) => s.older);
    return ThreadViewport(
      firstVisible: shown.first.pk,
      lastVisible: shown.last.pk,
      atBottom: _atBottom,
      anchor: (pk: anchor.pk, shift: anchor.shift),
    );
  }

  /// R6: back to the newest message, scrolling when it is near, else
  /// jumping, or loading the newest page when it isn't loaded.
  Future<void> _toBottom() async {
    final state = ref.read(_provider);
    if (!state.live) {
      await _controller.showLatest();
      return;
    }
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    final distance = position.pixels - position.minScrollExtent;
    if (distance > kScrollToBottomJumpScreens * position.viewportDimension) {
      _scroll.jumpTo(position.minScrollExtent);
    } else {
      await _scroll.animateTo(
        position.minScrollExtent,
        duration: kScrollToBottomDuration,
        curve: Curves.easeOutCubic,
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    ref.listen(_provider, _onState);
    final status = ref.watch(_provider.select((s) => s.status));
    final layout = ref.watch(_provider.select((s) => s.layout));
    final colors = context.colors;
    final l10n = context.l10n;
    if (status case AsyncError()) {
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              l10n.threadLoadFailed,
              style: Theme.of(context).textTheme.bodyMedium
                  ?.copyWith(color: colors.ink2),
            ),
            TextButton(
              key: const ValueKey('thread-retry'),
              onPressed: _controller.retry,
              child: Text(l10n.threadRetry),
            ),
          ],
        ),
      );
    }
    if (status is AsyncLoading) {
      return const Center(child: CircularProgressIndicator());
    }
    if (layout.older.isEmpty && layout.newer.isEmpty) {
      return Center(
        child: Text(
          l10n.threadEmpty,
          style: Theme.of(context).textTheme.bodyMedium
              ?.copyWith(color: colors.ink2),
        ),
      );
    }
    if (!identical(layout, _builtLayout)) {
      _builtLayout = layout;
      // A SliverList lays out again when its children change, not when only
      // their count does: an older page at the far end would leave its
      // scroll extent behind, and the view would still think it is near
      // the top. The new slivers of a fresh layout lay out anyway.
      for (final key in [_olderKey, _newerKey]) {
        key.currentContext?.findRenderObject()?.markNeedsLayout();
      }
    }
    _scheduleReport();
    return LayoutBuilder(
      builder: (context, constraints) {
        final maxWidth = math.min(
          constraints.maxWidth * kBubbleWidthFactor,
          kBubbleMaxWidth,
        );
        Widget entry(int key) => _Entry(
          key: ValueKey<int>(key),
          chat: widget.chat,
          entry: key,
          maxWidth: maxWidth,
          group: widget.group,
          launchLink: widget.launchLink,
        );
        return Stack(
          children: [
            Positioned.fill(
              child: Semantics(
                label: l10n.threadMessagesLabel,
                container: true,
                child: CustomScrollView(
                  key: const ValueKey('thread-scroll'),
                  controller: _scroll,
                  reverse: true,
                  center: _olderKey,
                  slivers: [
                    SliverList.builder(
                      key: _newerKey,
                      itemCount: layout.newer.length,
                      findChildIndexCallback: (key) => key is ValueKey<int>
                          ? layout.newerIndexOf(key.value)
                          : null,
                      itemBuilder: (context, i) => entry(layout.newer[i]),
                    ),
                    SliverList.builder(
                      key: _olderKey,
                      itemCount: layout.older.length,
                      findChildIndexCallback: (key) => key is ValueKey<int>
                          ? layout.olderIndexOf(key.value)
                          : null,
                      itemBuilder: (context, i) => entry(layout.older[i]),
                    ),
                  ],
                ),
              ),
            ),
            PositionedDirectional(
              end: 16,
              bottom: 16,
              child: _BottomButton(
                chat: widget.chat,
                atBottom: _atBottom,
                onPressed: () => unawaited(_toBottom()),
              ),
            ),
          ],
        );
      },
    );
  }
}

/// The scroll-to-bottom button while the newest message doesn't show: its
/// own consumer, so new counts rebuild only it.
class _BottomButton extends ConsumerWidget {
  const _BottomButton({
    required this.chat,
    required this.atBottom,
    required this.onPressed,
  });

  final ChatRef chat;
  final bool atBottom;
  final VoidCallback onPressed;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final (live, count) = ref.watch(
      threadControllerProvider(chat).select((s) => (s.live, s.newCount)),
    );
    if (live && atBottom) return const SizedBox.shrink();
    return ScrollToBottomButton(
      key: const ValueKey('scroll-to-bottom'),
      count: count,
      onPressed: onPressed,
    );
  }
}

/// One entry of the thread: a day's separator, or a message's bubble,
/// highlighted while a jump's target. It selects its own message, so a
/// change of one message rebuilds only its bubble (R8).
class _Entry extends ConsumerWidget {
  const _Entry({
    super.key,
    required this.chat,
    required this.entry,
    required this.maxWidth,
    required this.group,
    required this.launchLink,
  });

  final ChatRef chat;
  final int entry;
  final double maxWidth;
  final bool group;
  final LinkLauncher launchLink;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (ThreadLayout.isDay(entry)) {
      return DateSeparator(
        day: ThreadLayout.dayOf(entry),
        now: ref.watch(threadClockProvider)(),
      );
    }
    final (message, highlighted) = ref.watch(
      threadControllerProvider(chat)
          .select((s) => (s.window.message(entry), s.highlighted == entry)),
    );
    if (message == null) return const SizedBox.shrink();
    if (message.kind == MessageKindDto.system) {
      return SystemLine(message: message);
    }
    final controller = ref.read(threadControllerProvider(chat).notifier);
    final body = message.body ?? '';
    final bubble = TextBubble(
      message: message,
      maxWidth: maxWidth,
      showSender: group,
      launchLink: launchLink,
      nodes: body.isEmpty || message.revoked
          ? null
          : controller.parsedText(message),
      onQuoteTap: (msg) =>
          unawaited(jumpAndTell(context, controller.jumpToMessage(msg))),
    );
    if (!highlighted) return bubble;
    return ColoredBox(
      key: ValueKey('highlight-$entry'),
      color: context.colors.accent.withValues(alpha: 0.2),
      child: bubble,
    );
  }
}
