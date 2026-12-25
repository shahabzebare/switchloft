import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';

part 'inbox_sessions.g.dart';

/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, kept up to date by the session events.
@Riverpod(keepAlive: true)
class InboxSessions extends _$InboxSessions {
  @override
  List<SessionDto> build() => const [];
}
