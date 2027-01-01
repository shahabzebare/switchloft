import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../data/thread_repository.dart';
import 'message_window.dart';
import 'pending_jump.dart';

part 'thread_controller.g.dart';

/// How long a jump's target stays highlighted (spec M3-10, R4, R5).
const Duration kJumpHighlight = Duration(seconds: 2);

/// The most messages a thread keeps: [kMessageWindowCap]. Tests set a
/// smaller one.
@Riverpod(keepAlive: true)
int threadWindowCap(Ref ref) => kMessageWindowCap;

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

/// A chat's thread (`threadControllerProvider(chat)`; spec M3-10).
///
/// It opens at the newest page, pages older and newer as the view asks
/// (R2), jumps to a date or a message (R4, R5), keeps the window under its
/// cap (R9), and keeps the loaded messages up to date from the core's
/// `MessagesChanged` (R8, R10): it reads the ones it holds with
/// `messageRows`, once per batch of events, at most 200 a call, and places
/// new ones at the bottom while the newest page is loaded (R6). A newer
/// answer about a message wins over an older one.
///
/// What fails is logged by the error's type only: its text can hold a
/// message's.
@riverpod
class ThreadController extends _$ThreadController {
  late ThreadRepository _repository;
  late MessageWindow _window;

  /// Goes up with each window that replaces the last (a jump, back to the
  /// newest, a retry): answers for an older one are dropped.
  int _generation = 0;

  /// Goes up with each jump: an older jump's answer is dropped.
  int _jump = 0;

  /// The events that came while the first page was on its way. Null once
  /// it came.
  List<UiEvent>? _waiting = [];

  Future<void>? _olderInFlight;
  Future<void>? _newerInFlight;

  /// Whether the last older page came back empty with a cursor: the next
  /// one waits for the user to scroll.
  bool _olderStalled = false;

  /// The last viewport the view reported, while it fits the layout.
  ThreadViewport? _viewport;
  bool _atBottom = true;

  /// The newest message the window has held: one newer is new (R6). A
  /// message the window doesn't hold yet doesn't move it.
  ({int ts, int pk})? _newestKnown;

  /// New messages counted for the button before the window holds them: told
  /// of while newer ones were still to page in. Their page doesn't count
  /// them again (R6).
  final Set<int> _countedAhead = {};

  /// The messages to read once this batch of events is handled.
  final Set<int> _toRead = {};
  bool _readScheduled = false;

  /// Goes up with each change told and each read.
  int _clock = 0;

  /// When each message was last told of, by [_clock]: a read's answer that
  /// something newer overtook is dropped, and so is a page's copy of a
  /// message told of after the page started.
  final Map<int, int> _touched = {};

  /// How many pages and reads are on their way: [_touched] is kept while
  /// any is.
  int _inFlight = 0;

  Timer? _highlight;

  @override
  ThreadState build(ChatRef chat) {
    _repository = ref.watch(threadRepositoryProvider);
    _window = MessageWindow(cap: ref.watch(threadWindowCapProvider));
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listener = dispatcher.listen(
      UiEventKey(UiEventType.messages, chat),
      _onMessages,
    );
    ref.onDispose(() {
      listener.dispose();
      _highlight?.cancel();
    });
    final pending = ref.read(pendingJumpProvider);
    if (pending != null && pending.chat == chat) {
      unawaited(_openAt(pending));
    } else {
      unawaited(_open(++_generation));
    }
    return ThreadState(window: _window, layout: _window.layout);
  }

  /// Opens at [jump]'s message, the search hit it was opened for (spec
  /// M3-21, R5), and takes the jump. A jump that doesn't find it opens at
  /// the newest page, unless something newer took over.
  Future<void> _openAt(ThreadJump jump) async {
    // Not while the thread is built: it changes another provider.
    await Future<void>.value();
    if (!ref.mounted) return;
    ref.read(pendingJumpProvider.notifier).clear(jump);
    final result = await jumpToMessage(jump.msg);
    if (!ref.mounted) return;
    if (result == JumpResult.jumped || result == JumpResult.cancelled) return;
    await _open(++_generation);
  }

  // ---- Pages (R2) ----------------------------------------------------------

  bool _isCurrent(int generation) => ref.mounted && generation == _generation;

  Future<void> _open(int generation) async {
    try {
      final page = await _repository.newest(chat);
      if (!_isCurrent(generation)) return;
      _window.replace(page);
      _countedAhead.clear();
      _remember(_window.newest);
      state = state.copyWith(
        layout: _window.layout,
        revision: state.revision + 1,
        loaded: true,
        setError: true,
        generation: state.generation + 1,
        placement: ThreadPlacement.bottom,
      );
      final waiting = _waiting ?? const [];
      _waiting = null;
      waiting.forEach(_apply);
    } on Object catch (error) {
      if (!_isCurrent(generation)) return;
      state = state.copyWith(error: error, setError: true);
    }
  }

  /// Loads the page before the oldest loaded message, unless one is on its
  /// way, the chat's start is loaded or a jump runs. After an older page
  /// that came back empty short of the start, it waits for [force]: the
  /// user scrolling, not a layout.
  Future<void> loadOlder({bool force = false}) {
    if (_olderInFlight case final inFlight?) return inFlight;
    if (!state.loaded || _window.reachedOldest || state.jumping) {
      return Future.value();
    }
    // A page or more is loaded beyond what shows: the view's extent is
    // behind; the next layout catches up.
    if (_loadedBeyond(ThreadEnd.oldest) >= kThreadPageSize) {
      return Future.value();
    }
    if (_olderStalled && !force) return Future.value();
    _olderStalled = false;
    late final Future<void> started;
    started = _loadOlder(_generation).whenComplete(() {
      if (identical(_olderInFlight, started)) _olderInFlight = null;
    });
    return _olderInFlight = started;
  }

  Future<void> _loadOlder(int generation) async {
    state = state.copyWith(loadingOlder: true);
    final since = _clock;
    // The page goes before this message; if the oldest changes meanwhile (a
    // trim dropped it), the page no longer joins the window.
    final from = _window.oldest?.pk;
    _inFlight++;
    try {
      var cursor = _window.olderCursor;
      if (cursor == null && _window.olderMissing) {
        final oldest = _window.oldest;
        if (oldest == null) return;
        cursor = (await _repository.around(
          chat,
          _msg(oldest),
          radius: 0,
        )).older;
      }
      if (cursor == null || !_isCurrent(generation)) return;
      final page = await _repository.older(chat, cursor);
      if (!_isCurrent(generation) || _window.oldest?.pk != from) return;
      _window.addOlder(page);
      if (page.items.isEmpty && page.older != null) _olderStalled = true;
      _changed();
      _rereadTouched(page.items, since);
      _trim(keep: ThreadEnd.oldest);
    } on Object catch (error) {
      debugPrint(
        'the thread could not load older messages: ${error.runtimeType}',
      );
    } finally {
      _inFlight--;
      if (ref.mounted) state = state.copyWith(loadingOlder: false);
      _settle();
    }
  }

  /// Loads the page after the newest loaded message, unless one is on its
  /// way, the newest is loaded or a jump runs.
  Future<void> loadNewer() {
    if (_newerInFlight case final inFlight?) return inFlight;
    if (!state.loaded || _window.reachedNewest || state.jumping) {
      return Future.value();
    }
    if (_loadedBeyond(ThreadEnd.newest) >= kThreadPageSize) {
      return Future.value();
    }
    late final Future<void> started;
    started = _loadNewer(_generation).whenComplete(() {
      if (identical(_newerInFlight, started)) _newerInFlight = null;
    });
    return _newerInFlight = started;
  }

  Future<void> _loadNewer(int generation) async {
    state = state.copyWith(loadingNewer: true);
    final since = _clock;
    // As in _loadOlder: the page goes after this message, or nowhere.
    final from = _window.newest?.pk;
    _inFlight++;
    try {
      var cursor = _window.newerCursor;
      if (cursor == null && _window.newerMissing) {
        final newest = _window.newest;
        if (newest == null) return;
        cursor = (await _repository.around(
          chat,
          _msg(newest),
          radius: 0,
        )).newer;
        if (cursor == null &&
            _isCurrent(generation) &&
            _window.newest?.pk == from) {
          // Nothing newer is stored: the window is live again.
          _window.addNewer(const MessagePage(items: []));
          _changed();
          return;
        }
      }
      if (cursor == null || !_isCurrent(generation)) return;
      final page = await _repository.newer(chat, cursor);
      if (!_isCurrent(generation) || _window.newest?.pk != from) return;
      // Messages newer than any the thread knew are new: they count for the
      // button while the user reads older ones (R6).
      final known = _newestKnown;
      final fresh = [
        for (final m in page.items)
          if (!_window.contains(m.pk) &&
              !_countedAhead.contains(m.pk) &&
              (known == null || _isAfter(m, known)))
            m,
      ];
      _window.addNewer(page);
      _countedAhead.removeAll(page.items.map((m) => m.pk));
      page.items.forEach(_remember);
      if (fresh.isEmpty) {
        _changed();
      } else {
        _arrived(fresh.length, appended: true);
      }
      _rereadTouched(page.items, since);
      _trim(keep: ThreadEnd.newest);
    } on Object catch (error) {
      debugPrint(
        'the thread could not load newer messages: ${error.runtimeType}',
      );
    } finally {
      _inFlight--;
      if (ref.mounted) state = state.copyWith(loadingNewer: false);
      _settle();
    }
  }

  /// How many loaded messages are beyond what shows toward [end], by the
  /// last viewport; 0 when that isn't known.
  int _loadedBeyond(ThreadEnd end) {
    final viewport = _viewport;
    if (viewport == null) return 0;
    switch (end) {
      case ThreadEnd.oldest:
        return _window.indexOf(viewport.firstVisible) ?? 0;
      case ThreadEnd.newest:
        final last = _window.indexOf(viewport.lastVisible);
        return last == null ? 0 : _window.length - 1 - last;
    }
  }

  /// Loads the first page again, after it failed.
  void retry() {
    if (state.error == null) return;
    _waiting ??= [];
    state = state.copyWith(setError: true);
    unawaited(_open(++_generation));
  }

  // ---- Jumps (R4, R5) ------------------------------------------------------

  /// Jumps to the first message on or after local midnight of [day] (R4):
  /// `message_at_or_after`, which can page the chat's history from the
  /// server first while [ThreadState.jumping] shows, then [kQuoteRadius]
  /// messages on each side of it, laid out afresh around it, highlighted
  /// for [kJumpHighlight].
  Future<JumpResult> jumpToDate(DateTime day) async {
    final jump = ++_jump;
    state = state.copyWith(jumping: true);
    try {
      final msg = await _repository.atOrAfter(chat, day);
      if (!ref.mounted || jump != _jump) return JumpResult.cancelled;
      if (msg == null) {
        state = state.copyWith(jumping: false);
        return JumpResult.noneThatNew;
      }
      return await _jumpTo(jump, msg);
    } on BridgeError catch (error) {
      return _jumpFailed(jump, error);
    } on Object catch (error) {
      return _jumpBroke(jump, error);
    }
  }

  /// Jumps to [msg] (R5): [kQuoteRadius] messages on each side of it, laid
  /// out afresh around it, highlighted for [kJumpHighlight]. A message that
  /// isn't stored is [JumpResult.notCached], and nothing moves.
  Future<JumpResult> jumpToMessage(MsgRef msg) async {
    final jump = ++_jump;
    state = state.copyWith(jumping: true);
    try {
      return await _jumpTo(jump, msg);
    } on BridgeError catch (error) {
      return _jumpFailed(jump, error);
    } on Object catch (error) {
      return _jumpBroke(jump, error);
    }
  }

  Future<JumpResult> _jumpTo(int jump, MsgRef msg) async {
    final page = await _repository.around(chat, msg);
    if (!ref.mounted || jump != _jump) return JumpResult.cancelled;
    final target = page.items.where((m) => m.msgId == msg.msgId).firstOrNull;
    if (target == null) {
      state = state.copyWith(jumping: false);
      return JumpResult.notCached;
    }
    _generation++;
    _window.replace(page, anchorPk: target.pk);
    // A thread that opened at a jump (spec M3-21, R5) has its events now.
    final waiting = _waiting;
    _waiting = null;
    _countedAhead.removeWhere(_window.contains);
    _olderStalled = false;
    _viewport = null;
    _highlight?.cancel();
    _highlight = Timer(kJumpHighlight, () {
      if (ref.mounted && state.highlighted == target.pk) {
        state = state.copyWith(highlighted: null, setHighlighted: true);
      }
    });
    state = state.copyWith(
      layout: _window.layout,
      revision: state.revision + 1,
      loaded: true,
      setError: true,
      jumping: false,
      generation: state.generation + 1,
      placement: ThreadPlacement.jump,
      highlighted: target.pk,
      setHighlighted: true,
    );
    waiting?.forEach(_apply);
    return JumpResult.jumped;
  }

  /// A jump failed with something other than the core's error: it ends,
  /// so paging goes on. Only the error's type is logged: its text can hold
  /// a message's.
  JumpResult _jumpBroke(int jump, Object error) {
    debugPrint('a jump in the thread failed: ${error.runtimeType}');
    if (!ref.mounted || jump != _jump) return JumpResult.cancelled;
    state = state.copyWith(jumping: false);
    return JumpResult.failed;
  }

  JumpResult _jumpFailed(int jump, BridgeError error) {
    if (!ref.mounted || jump != _jump) return JumpResult.cancelled;
    state = state.copyWith(jumping: false);
    return switch (error.code) {
      ErrorCode.notCached => JumpResult.notCached,
      ErrorCode.cancelled => JumpResult.cancelled,
      _ => JumpResult.failed,
    };
  }

  /// Goes back to the newest page, laid out at the bottom (R6), unless it
  /// is loaded: the view scrolls down to it then.
  Future<void> showLatest() async {
    if (_window.reachedNewest && state.loaded) {
      state = state.copyWith(newCount: 0);
      return;
    }
    final jump = ++_jump;
    final generation = ++_generation;
    try {
      final page = await _repository.newest(chat);
      if (!_isCurrent(generation) || jump != _jump) return;
      _window.replace(page);
      _countedAhead.clear();
      _remember(_window.newest);
      _olderStalled = false;
      _viewport = null;
      state = state.copyWith(
        layout: _window.layout,
        revision: state.revision + 1,
        jumping: false,
        generation: state.generation + 1,
        placement: ThreadPlacement.bottom,
        newCount: 0,
      );
    } on Object catch (error) {
      debugPrint(
        'the thread could not load its newest page: ${error.runtimeType}',
      );
    }
  }

  // ---- The view ------------------------------------------------------------

  /// The view laid out [viewport]: it trims the window with it (R9), and
  /// the count of new messages goes once the bottom shows (R6).
  void viewportChanged(ThreadViewport viewport) {
    _viewport = viewport;
    _atBottom = viewport.atBottom;
    if (viewport.atBottom && _window.reachedNewest && state.newCount != 0) {
      state = state.copyWith(newCount: 0);
    }
    _trim();
  }

  /// Trims the window to its cap with the last viewport (R9). A re-anchor
  /// tells the view its shift; until the next report its candidate is stale,
  /// but what shows is not, so a page that loads meanwhile is still trimmed.
  ///
  /// After a page loads, [keep] is its end: the page the user pages toward
  /// never goes as it comes. Without a viewport nothing goes.
  void _trim({ThreadEnd? keep}) {
    final viewport = _viewport;
    if (viewport == null || _window.length <= _window.cap) return;
    final result = _window.trim(
      firstVisible: viewport.firstVisible,
      lastVisible: viewport.lastVisible,
      anchor: viewport.anchor,
      keep: keep,
    );
    if (result.dropped == 0 && !result.reanchored) return;
    if (result.reanchored) {
      _viewport = ThreadViewport(
        firstVisible: viewport.firstVisible,
        lastVisible: viewport.lastVisible,
        atBottom: viewport.atBottom,
      );
    }
    state = state.copyWith(
      layout: _window.layout,
      revision: state.revision + 1,
      anchorVersion: result.reanchored ? state.anchorVersion + 1 : null,
      anchorShift: result.reanchored ? result.shift : null,
    );
  }

  /// How many pages and reads are on their way, for tests.
  @visibleForTesting
  int get inFlight => _inFlight;

  /// For tests: trims with the last viewport now.
  @visibleForTesting
  void trim() => _trim();

  // ---- MessagesChanged (R8, R10) -------------------------------------------

  void _onMessages(UiEvent event) {
    final waiting = _waiting;
    if (waiting != null) {
      waiting.add(event);
    } else {
      _apply(event);
    }
  }

  void _apply(UiEvent event) {
    if (event is! UiEvent_MessagesChanged) return;
    final pks = [for (final pk in event.pks) pk.toInt()];
    if (pks.isEmpty) {
      _readAll();
      return;
    }
    for (final pk in pks) {
      _touched[pk] = ++_clock;
    }
    _toRead.addAll(pks);
    _scheduleRead();
  }

  /// Once the whole batch is handled: one read of its messages.
  void _scheduleRead() {
    if (_readScheduled) return;
    _readScheduled = true;
    scheduleMicrotask(() {
      _readScheduled = false;
      if (!ref.mounted) return;
      final pks = [..._toRead];
      _toRead.clear();
      unawaited(_read(pks));
    });
  }

  /// "Too many to tell" (R10): every loaded message is read again, the
  /// loaded range is paged again from its cursor for rows stored inside it,
  /// and, when the newest is loaded, newer ones are paged in after it.
  void _readAll() {
    for (final message in _window.messages) {
      _touched[message.pk] = ++_clock;
      _toRead.add(message.pk);
    }
    _scheduleRead();
    unawaited(_repage(_generation));
    if (_window.reachedNewest) {
      // Newer ones page in after the newest loaded message, in order. Until
      // then, one that is told of on its own waits for its page rather than
      // going at the bottom ahead of the ones before it.
      _window.markNewerMissing();
      _changed();
      unawaited(loadNewer());
    }
  }

  /// Pages the loaded range again, newer from its older cursor (from the
  /// chat's start once that is loaded), [kRangePageSize] at a time, and
  /// places what it doesn't hold where it sorts: rows a gap-fill or a merge
  /// stored inside it, which no event names.
  Future<void> _repage(int generation) async {
    final newest = _window.newest;
    if (newest == null) return;
    final bound = _key(newest);
    final found = <MessageDto>[];
    _inFlight++;
    try {
      var cursor = _window.olderCursor;
      if (cursor == null && _window.olderMissing) {
        final oldest = _window.oldest;
        if (oldest == null) return;
        cursor = (await _repository.around(
          chat,
          _msg(oldest),
          radius: 0,
        )).older;
      }
      // The window holds at most its cap: a few pages reach past it.
      final calls = _window.cap ~/ kRangePageSize + 2;
      for (var call = 0; call < calls; call++) {
        if (!_isCurrent(generation)) return;
        final page = await _repository.range(chat, cursor);
        if (!_isCurrent(generation)) return;
        var past = false;
        for (final message in page.items) {
          if (_isAfter(message, bound)) {
            past = true;
            break;
          }
          if (!_window.contains(message.pk)) found.add(message);
        }
        if (past || page.items.isEmpty || page.newer == null) break;
        cursor = page.newer;
      }
    } on Object catch (error) {
      debugPrint(
        'the thread could not page its messages again: ${error.runtimeType}',
      );
    } finally {
      _inFlight--;
    }
    if (!_isCurrent(generation)) return;
    var inserted = false;
    for (final message in found) {
      if (_window.insertWithin(message)) inserted = true;
    }
    if (inserted) _changed();
    _settle();
  }

  /// Reads [pks], [kMaxMessageRowsPerCall] at a time, and applies each
  /// answer, for the messages it is still the newest word on.
  Future<void> _read(List<int> pks) async {
    final generation = _generation;
    for (var start = 0; start < pks.length; start += kMaxMessageRowsPerCall) {
      final batch = pks.sublist(
        start,
        min(start + kMaxMessageRowsPerCall, pks.length),
      );
      final tokens = {for (final pk in batch) pk: _touched[pk]};
      _inFlight++;
      List<MessageDto>? rows;
      try {
        rows = await _repository.rows(chat, batch);
      } on Object catch (error) {
        debugPrint(
          'the thread could not read ${batch.length} messages: '
          '${error.runtimeType}',
        );
      } finally {
        _inFlight--;
      }
      if (!_isCurrent(generation)) return;
      if (rows != null) {
        _place([
          for (final row in rows)
            if (tokens.containsKey(row.pk) &&
                _touched[row.pk] == tokens[row.pk])
              row,
        ]);
      }
      _settle();
    }
  }

  /// Applies rows read: loaded ones in place; new ones at the bottom while
  /// the newest is loaded, counted while the user reads older ones (R6);
  /// late ones inside the loaded range where they sort.
  void _place(List<MessageDto> rows) {
    if (rows.isEmpty) return;
    final known = [
      for (final row in rows)
        if (_window.contains(row.pk)) row,
    ];
    final updated = _window.update(known);
    final newest = _window.newest;
    final remembered = _newestKnown;
    final live = <MessageDto>[];
    var fresh = 0;
    var inserted = false;
    for (final row in rows) {
      if (_window.contains(row.pk)) continue;
      final isNew = remembered == null || _isAfter(row, remembered);
      if (_window.reachedNewest &&
          (newest == null || _isAfter(row, _key(newest)))) {
        live.add(row);
        if (isNew) fresh++;
      } else if (_window.insertWithin(row)) {
        inserted = true;
      } else if (isNew && _countedAhead.add(row.pk)) {
        // Newer ones page in first: it counts now, once.
        fresh++;
      }
    }
    if (live.isNotEmpty) _window.addLive(live);
    for (final row in rows) {
      if (_window.contains(row.pk)) _remember(row);
    }
    if (live.isNotEmpty || inserted || fresh > 0) {
      _arrived(fresh, appended: live.isNotEmpty);
    } else if (updated) {
      state = state.copyWith(revision: state.revision + 1);
    }
    _trim();
  }

  /// [count] new messages came; [appended] when some went at the bottom.
  void _arrived(int count, {required bool appended}) {
    final counted = !_atBottom || !_window.reachedNewest;
    state = state.copyWith(
      layout: _window.layout,
      revision: state.revision + 1,
      liveVersion: appended ? state.liveVersion + 1 : null,
      newCount: counted ? state.newCount + count : null,
    );
  }

  /// Reads again the messages of a page that were told of after it started:
  /// its copy can be older than what the store has now.
  void _rereadTouched(List<MessageDto> items, int since) {
    var any = false;
    for (final message in items) {
      if ((_touched[message.pk] ?? 0) > since) {
        _toRead.add(message.pk);
        any = true;
      }
    }
    if (any) _scheduleRead();
  }

  /// Forgets when messages were told of once no page or read needs it.
  void _settle() {
    if (_inFlight > 0 || _toRead.isNotEmpty) return;
    _touched.clear();
  }

  /// The window changed: the layout and revision follow.
  void _changed() {
    state = state.copyWith(
      layout: _window.layout,
      revision: state.revision + 1,
    );
  }

  void _remember(MessageDto? message) {
    if (message == null) return;
    final known = _newestKnown;
    if (known == null || _isAfter(message, known)) _newestKnown = _key(message);
  }

  static ({int ts, int pk}) _key(MessageDto message) =>
      (ts: message.ts, pk: message.pk);

  /// Whether [message] sorts after [key] in the chat: by time, then row id.
  static bool _isAfter(MessageDto message, ({int ts, int pk}) key) =>
      message.ts > key.ts || (message.ts == key.ts && message.pk > key.pk);

  MsgRef _msg(MessageDto message) => MsgRef(
    serverId: chat.serverId,
    session: chat.session,
    msgId: message.msgId,
  );
}
