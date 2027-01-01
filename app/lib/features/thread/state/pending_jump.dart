import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';

part 'pending_jump.g.dart';

/// A message a thread jumps to when it opens (spec M3-21, R5): a search
/// hit that opened its chat.
@immutable
final class ThreadJump {
  /// A jump to [msg] in [chat].
  const ThreadJump(this.chat, this.msg);

  /// The chat whose thread jumps.
  final ChatRef chat;

  /// The message it jumps to.
  final MsgRef msg;

  @override
  bool operator ==(Object other) =>
      other is ThreadJump && other.chat == chat && other.msg == msg;

  @override
  int get hashCode => Object.hash(chat, msg);
}

/// The jump the next thread of its chat makes when it opens, instead of
/// opening at the newest page: a search hit sets it, then opens the chat
/// (spec M3-21, R5). The thread takes it.
@Riverpod(keepAlive: true)
class PendingJump extends _$PendingJump {
  @override
  ThreadJump? build() => null;

  /// The next thread of [jump]'s chat opens at its message.
  void set(ThreadJump jump) => state = jump;

  /// Forgets [jump], if it is still the pending one.
  void clear(ThreadJump jump) {
    if (state == jump) state = null;
  }
}
