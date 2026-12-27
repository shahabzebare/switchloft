// InboxQuery as text, for comparing: the generated class compares its
// sessions list by identity. Not a test file.
import 'package:switchloft/core/bridge/core_api.dart';

/// [query]'s fields, as text.
String describeQuery(InboxQuery query) => [
  'sessions: ${[for (final s in query.sessions) '${s.serverId}/${s.name}']}',
  'unreadOnly: ${query.unreadOnly}',
  'groupsOnly: ${query.groupsOnly}',
  'labelId: ${query.labelId}',
  'archived: ${query.archived}',
  'cursor: ${query.cursor?.value}',
  'limit: ${query.limit}',
].join(', ');
