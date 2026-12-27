import 'dart:async';

import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../data/inbox_repository.dart';

part 'inbox_sessions.g.dart';

/// The sessions the inbox has a chip for (spec M3-09, R5): every session
/// of every server, in the core's order, kept up to date by the session
/// events. None when they can't be listed: the chips are a filter, and
/// the list still works without them.
@Riverpod(keepAlive: true)
class InboxSessions extends _$InboxSessions {
  /// The sessions that went while the list was on its way.
  final Set<SessionRef> _gone = {};

  @override
  List<SessionDto> build() {
    // A core that didn't start is asked nothing.
    if (ref.watch(coreStartErrorProvider) != null) return const [];
    // Listen first: a change while the list is read comes as an event.
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listener = dispatcher.listen(
      const UiEventKey(UiEventType.session),
      _onSession,
    );
    ref.onDispose(listener.dispose);
    unawaited(_load(ref.watch(inboxRepositoryProvider)));
    return const [];
  }

  Future<void> _load(InboxRepository repository) async {
    try {
      final listed = await repository.sessions();
      if (!ref.mounted) return;
      // An event that came first is newer than the list: it wins.
      final told = {for (final session in state) _refOf(session): session};
      state = [
        for (final session in listed)
          if (!_gone.contains(_refOf(session)))
            told.remove(_refOf(session)) ?? session,
        ...told.values,
      ];
    } on BridgeError {
      // No chips: see the class doc.
    }
  }

  void _onSession(UiEvent event) {
    switch (event) {
      case UiEvent_SessionUpsert(field0: final session):
        final ref = _refOf(session);
        _gone.remove(ref);
        final index = state.indexWhere((known) => _refOf(known) == ref);
        state = index < 0
            ? [...state, session]
            : ([...state]..[index] = session);
      case UiEvent_SessionRemoved(field0: final gone):
        _gone.add(gone);
        state = [
          for (final session in state)
            if (_refOf(session) != gone) session,
        ];
      case _:
        // A status: the chips don't show it.
        break;
    }
  }

  static SessionRef _refOf(SessionDto session) =>
      SessionRef(serverId: session.serverId, name: session.name);
}
