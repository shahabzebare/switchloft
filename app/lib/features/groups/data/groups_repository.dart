import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';

part 'groups_repository.g.dart';

/// How many members one page of a group's drawer has (spec M3-22, R6).
const int groupMembersPageSize = 100;

/// A group drawer's calls to the core (spec M3-22): the group's details
/// and its members, as this computer stores them. Every call throws the
/// core's [BridgeError] when it fails.
class GroupsRepository {
  /// The group calls of [core].
  const GroupsRepository(this._core);

  final CoreApi _core;

  /// [chat]'s details. The core refreshes them in the background when they
  /// are old.
  Future<GroupInfoDto> info(ChatRef chat) => _core.groupInfo(chat);

  /// The members of [chat] that [query] matches, from [cursor] on, at most
  /// [limit] of them.
  Future<ParticipantPageDto> members(
    ChatRef chat, {
    String query = '',
    Cursor? cursor,
    int limit = groupMembersPageSize,
  }) =>
      _core.groupParticipants(chat, query: query, cursor: cursor, limit: limit);
}

/// The app's [GroupsRepository], on the core it talks to.
@Riverpod(keepAlive: true)
GroupsRepository groupsRepository(Ref ref) =>
    GroupsRepository(ref.watch(coreApiProvider));
