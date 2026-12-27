import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import 'message_window.dart';

part 'thread_controller.g.dart';

/// How long a jump's target stays highlighted (spec M3-10, R4, R5).
const Duration kJumpHighlight = Duration(seconds: 2);

/// How a new window is placed when the view lays it out afresh.
enum ThreadPlacement {
  /// At the bottom: the newest message shows.
  bottom,

  /// Around the jump's target, near the top.
  jump,
}

/// How a jump ended.
enum JumpResult {
  /// The target shows, highlighted.
  jumped,

  /// No message is that new: nothing moved.
  noneThatNew,

  /// The message isn't stored: nothing moved.
  notCached,

  /// A newer jump took over.
  cancelled,

  /// It failed: nothing moved.
  failed,
}

/// What the view reports after a layout.
@immutable
final class ThreadViewport {
  /// A report.
  const ThreadViewport({
    required this.firstVisible,
    required this.lastVisible,
    required this.atBottom,
    this.anchor,
  });

  /// The oldest message that shows.
  final int firstVisible;

  /// The newest message that shows.
  final int lastVisible;

  /// Whether the view is at its bottom.
  final bool atBottom;

  /// A message that shows to re-anchor on.
  final AnchorCandidate? anchor;
}

/// What a thread shows (spec M3-10): its loaded messages, how the view
/// lays them out, and what goes on.
///
/// The [window] is the controller's and changes in place; [revision] says
/// when. A widget selects the part it shows: the view the [layout] (a new
/// object only when entries come, go or move), a bubble its message.
@immutable
final class ThreadState {
  /// A state.
  const ThreadState({
    required this.window,
    required this.layout,
    this.revision = 0,
    this.loaded = false,
    this.error,
    this.loadingOlder = false,
    this.loadingNewer = false,
    this.jumping = false,
    this.generation = 0,
    this.placement = ThreadPlacement.bottom,
    this.anchorVersion = 0,
    this.anchorShift = 0,
    this.liveVersion = 0,
    this.highlighted,
    this.newCount = 0,
  });

  /// The loaded messages.
  final MessageWindow window;

  /// What the slivers show.
  final ThreadLayout layout;

  /// Goes up with every change of [window].
  final int revision;

  /// Whether the first page came.
  final bool loaded;

  /// Why the first page failed, if it did.
  final Object? error;

  /// Whether an older page is on its way.
  final bool loadingOlder;

  /// Whether a newer page is on its way.
  final bool loadingNewer;

  /// Whether a jump looks for its target (R4: the progress shows).
  final bool jumping;

  /// Goes up whenever the window is replaced (the first page, a jump, back
  /// to the newest): the view lays the thread out afresh, as [placement]
  /// says.
  final int generation;

  /// Where the newest [generation] goes.
  final ThreadPlacement placement;

  /// Goes up when [trim] moved the anchor: the view moves its scroll
  /// position by [anchorShift] as it lays out the new slivers.
  final int anchorVersion;

  /// See [anchorVersion].
  final double anchorShift;

  /// Goes up when new messages went at the bottom: a view at the bottom
  /// stays there (R6).
  final int liveVersion;

  /// The message a jump went to, while it is highlighted.
  final int? highlighted;

  /// How many new messages came while the user read older ones (R6).
  final int newCount;

  /// The first page as an [AsyncValue]: loading, its error, or done.
  AsyncValue<void> get status => error != null
      ? AsyncError<void>(error!, StackTrace.empty)
      : loaded
      ? const AsyncData<void>(null)
      : const AsyncLoading<void>();

  /// Whether the newest message is loaded: new ones go at the bottom.
  bool get live => window.reachedNewest;

  /// This state with these values changed. [error] and [highlighted] are
  /// set as given, null included, when their `set…` flag is on.
  ThreadState copyWith({
    ThreadLayout? layout,
    int? revision,
    bool? loaded,
    Object? error,
    bool setError = false,
    bool? loadingOlder,
    bool? loadingNewer,
    bool? jumping,
    int? generation,
    ThreadPlacement? placement,
    int? anchorVersion,
    double? anchorShift,
    int? liveVersion,
    int? highlighted,
    bool setHighlighted = false,
    int? newCount,
  }) => ThreadState(
    window: window,
    layout: layout ?? this.layout,
    revision: revision ?? this.revision,
    loaded: loaded ?? this.loaded,
    error: setError ? error : this.error,
    loadingOlder: loadingOlder ?? this.loadingOlder,
    loadingNewer: loadingNewer ?? this.loadingNewer,
    jumping: jumping ?? this.jumping,
    generation: generation ?? this.generation,
    placement: placement ?? this.placement,
    anchorVersion: anchorVersion ?? this.anchorVersion,
    anchorShift: anchorShift ?? this.anchorShift,
    liveVersion: liveVersion ?? this.liveVersion,
    highlighted: setHighlighted ? highlighted : this.highlighted,
    newCount: newCount ?? this.newCount,
  );
}

/// A chat's thread.
@riverpod
class ThreadController extends _$ThreadController {
  @override
  ThreadState build(ChatRef chat) {
    final window = MessageWindow();
    return ThreadState(window: window, layout: window.layout);
  }

  /// Loads the page before the oldest loaded message.
  Future<void> loadOlder({bool force = false}) async {}

  /// Loads the page after the newest loaded message.
  Future<void> loadNewer() async {}

  /// Jumps to [day].
  Future<JumpResult> jumpToDate(DateTime day) async => JumpResult.failed;

  /// Jumps to [msg].
  Future<JumpResult> jumpToMessage(MsgRef msg) async => JumpResult.failed;

  /// Goes back to the newest page.
  Future<void> showLatest() async {}

  /// The view laid out [viewport].
  void viewportChanged(ThreadViewport viewport) {}

  /// Trims the window to its cap with the last viewport.
  void trim() {}

  /// Loads again after an error.
  void retry() {}
}
