import 'dart:async';

import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../data/groups_repository.dart';

part 'group_details.g.dart';

/// A group's details for its drawer (spec M3-22, R2, R5, R8, R9), as the
/// core stores them. The first read starts the core's refresh when they are
/// old; they are read again each time the group's chat changes, as when
/// that refresh ends or an event changes the group (R4). A read again
/// keeps the details that show until it comes, and when it fails.
@riverpod
class GroupDetails extends _$GroupDetails {
  /// Goes up with each read: an older answer is dropped.
  int _reads = 0;

  @override
  Future<GroupInfoDto> build(ChatRef chat) {
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listener = dispatcher.listen(
      UiEventKey(UiEventType.chat, chat),
      (_) => unawaited(reread()),
    );
    ref.onDispose(listener.dispose);
    _reads++;
    return ref.read(groupsRepositoryProvider).info(chat);
  }

  /// Reads the details again.
  Future<void> reread() async {
    final read = ++_reads;
    try {
      final info = await ref.read(groupsRepositoryProvider).info(chat);
      if (ref.mounted && read == _reads) state = AsyncData(info);
    } on BridgeError catch (error, stack) {
      if (!ref.mounted || read != _reads) return;
      // What shows stays: the next change reads again.
      if (!state.hasValue) state = AsyncError(error, stack);
    }
  }
}
