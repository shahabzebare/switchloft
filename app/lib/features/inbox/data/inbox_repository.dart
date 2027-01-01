import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../state/inbox_filter.dart';

part 'inbox_repository.g.dart';

/// How many chats one page of the inbox has (spec M3-09, R2).
const int inboxPageSize = 50;

/// The most chats one [InboxRepository.rows] call reads (spec M3-09, R11).
const int maxChatRowsPerCall = 200;

/// The inbox's calls to the core (spec M3-09): its pages and the rows of
/// chats that changed. Every call throws the core's [BridgeError] when it
/// fails.
class InboxRepository {
  /// The inbox of [core].
  const InboxRepository(this._core);

  final CoreApi _core;

  /// The page of [filter] after [cursor]: the first page without one.
  Future<ChatPage> page(InboxFilter filter, {Cursor? cursor}) =>
      _core.inbox(filter.query(cursor: cursor, limit: inboxPageSize));

  /// The rows of [chats] that [filter] lists, in the inbox's order. At most
  /// [maxChatRowsPerCall] chats.
  Future<List<ChatRowDto>> rows(InboxFilter filter, List<ChatRef> chats) =>
      _core.chatRows(filter.query(limit: maxChatRowsPerCall), chats);

  /// Every session of every server, for the session chips.
  Future<List<SessionDto>> sessions() => _core.listSessions();

  /// Fetches the avatars of [chats], the rows that show, in the background
  /// (spec M3-17, R2).
  Future<void> ensureAvatars(List<ChatRef> chats) => _core.ensureAvatars(chats);

  /// Marks [chat] read (spec M3-18, R2, R3).
  Future<void> markRead(ChatRef chat) => _core.markRead(chat);
}

/// The app's [InboxRepository], on the core it talks to.
@Riverpod(keepAlive: true)
InboxRepository inboxRepository(Ref ref) =>
    InboxRepository(ref.watch(coreApiProvider));
