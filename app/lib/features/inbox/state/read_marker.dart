import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../platform/window_activity.dart';
import '../../thread/state/thread_controller.dart';
import '../../thread/state/window_focus.dart';
import '../data/inbox_repository.dart';
import 'inbox_controller.dart';

part 'read_marker.g.dart';

/// Marks the open chat read while the user can read it (spec M3-18, R2,
/// R3): while its thread shows in a visible window that has the focus, #82's
/// focus signal. The thread area keeps one for its chat.
///
/// It calls the core's `markRead` when the chat has unread messages as it
/// comes into view, and again for each batch of new messages from the other
/// side while it is in view. Whatever comes while the window is blurred or
/// hidden, or before the thread shows, is marked read once it is in view
/// again. The core resets the counts at once, and tells WhatsApp at most once
/// in 5 s, as the user's setting allows.
///
/// A call that fails is logged by its type only, and the next new message
/// tries again.
@riverpod
class ReadMarker extends _$ReadMarker {
  late InboxRepository _repository;
  late ValueListenable<bool> _focused;

  /// Whether the chat has something unread that the core wasn't told about.
  bool _owed = false;

  @override
  void build(ChatRef chat) {
    _repository = ref.watch(inboxRepositoryProvider);
    _focused = ref.watch(windowActivityProvider).focused;
    _focused.addListener(_check);
    ref.onDispose(() => _focused.removeListener(_check));
    ref.listen(windowFocusProvider, (_, _) => _check());
    // More unread messages than before, as when the chat opens with some
    // or more came while it didn't show; not the reset, which has fewer.
    ref.listen(
      inboxControllerProvider.select((s) => s.peek(chat)?.unread ?? 0),
      (before, now) => _owe(now > (before ?? 0)),
      fireImmediately: true,
    );
    ref.listen(
      threadControllerProvider(chat).select((s) => s.incoming),
      (before, now) => _owe(now > (before ?? now)),
    );
  }

  void _owe(bool more) {
    if (!more) return;
    _owed = true;
    _check();
  }

  /// Whether the user can read the chat now: its thread shows in a visible
  /// window that has the focus.
  bool get _inView {
    final window = ref.read(windowFocusProvider);
    return window.visible && window.chat == chat && _focused.value;
  }

  void _check() {
    if (!ref.mounted || !_owed || !_inView) return;
    _owed = false;
    unawaited(_tell());
  }

  Future<void> _tell() async {
    try {
      await _repository.markRead(chat);
    } on Object catch (error) {
      // Its type only: the text can hold a phone number.
      debugPrint(
        'Switchloft: the chat was not marked read: '
        '${error.runtimeType}',
      );
    }
  }
}
