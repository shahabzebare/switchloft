import 'dart:async';

import 'package:flutter/widgets.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'window_focus.g.dart';

/// What the core is told about the window (spec M3-10, R7): whether it
/// shows, by Flutter's [AppLifecycleListener], and which chat's thread
/// shows in it. Each change goes to `set_window_state` once, never on a
/// timer. Window focus is #82's.
///
/// It starts as the core does: a visible window with no chat. The app keeps
/// it alive from its start, so that a hidden window is told also while no
/// thread ever showed.
@Riverpod(keepAlive: true)
class WindowFocus extends _$WindowFocus {
  late CoreApi _core;
  late bool _started;

  @override
  ({bool visible, ChatRef? chat}) build() {
    _core = ref.watch(coreApiProvider);
    // A core that didn't start is asked nothing.
    _started = ref.watch(coreStartErrorProvider) == null;
    final lifecycle = AppLifecycleListener(
      onShow: () => _set(visible: true),
      onHide: () => _set(visible: false),
    );
    ref.onDispose(lifecycle.dispose);
    return (visible: true, chat: null);
  }

  /// A thread of [chat] shows.
  void focus(ChatRef chat) => _set(chat: chat, setChat: true);

  /// The thread of [chat] went. Nothing changes when another chat's thread
  /// shows by then.
  void unfocus(ChatRef chat) {
    if (ref.mounted && state.chat == chat) _set(setChat: true);
  }

  void _set({bool? visible, ChatRef? chat, bool setChat = false}) {
    // A thread that goes with the app finds it gone.
    if (!ref.mounted) return;
    final now = (
      visible: visible ?? state.visible,
      chat: setChat ? chat : state.chat,
    );
    if (now == state) return;
    state = now;
    if (!_started) return;
    unawaited(
      _core
          .setWindowState(visible: now.visible, focusedChat: now.chat)
          .catchError(
            (Object error) => debugPrint(
              'the core was not told about the window: ${error.runtimeType}',
            ),
          ),
    );
  }
}
