import 'package:flutter/foundation.dart';

import '../../../core/bridge/core_api.dart';

/// The inbox's main filters (spec M3-09, R5): one at a time.
enum InboxView {
  /// Every chat that isn't archived.
  all,

  /// Chats with unread messages.
  unread,

  /// Groups.
  groups,

  /// Chats with one label. Hidden until labels are stored (#140).
  labels,

  /// Archived chats only.
  archived,
}

/// Which chats the inbox lists (spec M3-09, R5): a [view], and the
/// [sessions] picked with their chips. No session picked means every
/// session's chats.
@immutable
final class InboxFilter {
  /// A filter. The default lists every session's chats that aren't
  /// archived.
  const InboxFilter({
    this.view = InboxView.all,
    this.labelId,
    this.sessions = const {},
  });

  /// The main filter.
  final InboxView view;

  /// The label's WAHA id, for [InboxView.labels].
  final String? labelId;

  /// The sessions picked; every session when empty.
  final Set<SessionRef> sessions;

  /// This filter with [view] instead.
  InboxFilter withView(InboxView view, {String? labelId}) =>
      InboxFilter(view: view, labelId: labelId, sessions: sessions);

  /// This filter with [session] picked when it wasn't, and not when it was.
  InboxFilter toggleSession(SessionRef session) => InboxFilter(
    view: view,
    labelId: labelId,
    sessions: sessions.contains(session)
        ? ({...sessions}..remove(session))
        : {...sessions, session},
  );

  /// The core's query for this filter, from [cursor], [limit] chats long.
  /// The sessions come in one order: by server, then by name.
  InboxQuery query({Cursor? cursor, required int limit}) => InboxQuery(
    sessions: [...sessions]..sort(compareSessions),
    unreadOnly: view == InboxView.unread,
    groupsOnly: view == InboxView.groups,
    labelId: view == InboxView.labels ? labelId : null,
    archived: view == InboxView.archived,
    cursor: cursor,
    limit: limit,
  );

  @override
  bool operator ==(Object other) =>
      other is InboxFilter &&
      other.view == view &&
      other.labelId == labelId &&
      setEquals(other.sessions, sessions);

  @override
  int get hashCode =>
      Object.hash(view, labelId, Object.hashAllUnordered(sessions));

  @override
  String toString() => 'InboxFilter(${view.name}, $labelId, $sessions)';
}

/// Sessions in one order: by server id, then by name.
int compareSessions(SessionRef a, SessionRef b) {
  final server = a.serverId.compareTo(b.serverId);
  return server != 0 ? server : a.name.compareTo(b.name);
}
