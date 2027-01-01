import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'thread_repository.g.dart';

/// How many messages one page of a thread has (spec M3-10, R2).
const int kThreadPageSize = 50;

/// How many messages a jump loads on each side of its target (spec M3-10,
/// R4, R5).
const int kQuoteRadius = 25;

/// The most messages one [ThreadRepository.rows] call reads (spec M3-10,
/// R10).
const int kMaxMessageRowsPerCall = 200;

/// How many messages one [ThreadRepository.range] call reads: the most a
/// page has, so a window of 600 takes two.
const int kRangePageSize = 500;

/// The thread's calls to the core (spec M3-10). Every call throws the
/// core's [BridgeError] when it fails.
class ThreadRepository {
  /// The thread calls of [core].
  const ThreadRepository(this._core);

  final CoreApi _core;

  /// [chat]'s newest page.
  Future<MessagePage> newest(ChatRef chat) =>
      _core.messages(chat, dir: Direction.older, limit: kThreadPageSize);

  /// The page before [cursor].
  Future<MessagePage> older(ChatRef chat, Cursor cursor) => _core.messages(
    chat,
    cursor: cursor,
    dir: Direction.older,
    limit: kThreadPageSize,
  );

  /// The page after [cursor].
  Future<MessagePage> newer(ChatRef chat, Cursor cursor) => _core.messages(
    chat,
    cursor: cursor,
    dir: Direction.newer,
    limit: kThreadPageSize,
  );

  /// Up to [kRangePageSize] messages after [from], or from the chat's
  /// start without it: to page a loaded range again.
  Future<MessagePage> range(ChatRef chat, Cursor? from) => _core.messages(
    chat,
    cursor: from,
    dir: Direction.newer,
    limit: kRangePageSize,
  );

  /// [msg] and [radius] messages on each side of it.
  Future<MessagePage> around(
    ChatRef chat,
    MsgRef msg, {
    int radius = kQuoteRadius,
  }) => _core.messagesAround(chat, msg, radius: radius);

  /// [chat]'s first message on or after local midnight of [day].
  Future<MsgRef?> atOrAfter(ChatRef chat, DateTime day) =>
      _core.messageAtOrAfter(
        chat,
        DateTime(day.year, day.month, day.day).millisecondsSinceEpoch ~/ 1000,
      );

  /// The messages of [pks] in [chat], in its order. At most
  /// [kMaxMessageRowsPerCall].
  Future<List<MessageDto>> rows(ChatRef chat, List<int> pks) =>
      _core.messageRows(chat, pks);

  /// "Mark as read on phone" (spec M3-18, R4): whether a read went.
  Future<bool> markReadOnPhone(ChatRef chat) => _core.markReadOnPhone(chat);
}

/// The app's [ThreadRepository], on the core it talks to.
@Riverpod(keepAlive: true)
ThreadRepository threadRepository(Ref ref) =>
    ThreadRepository(ref.watch(coreApiProvider));
