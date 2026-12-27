import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';

part 'window_focus.g.dart';

/// What the core is told about the window (spec M3-10, R7).
@Riverpod(keepAlive: true)
class WindowFocus extends _$WindowFocus {
  @override
  ({bool visible, ChatRef? chat}) build() => (visible: true, chat: null);

  /// A thread of [chat] shows.
  void focus(ChatRef chat) {}

  /// The thread of [chat] is gone.
  void unfocus(ChatRef chat) {}
}
