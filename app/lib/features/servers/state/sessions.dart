import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../../../core/events/ui_event_dispatcher.dart';

part 'sessions.g.dart';

/// One server's sessions (spec M1-20, R2): their names in order and each
/// one's DTO.
@immutable
final class SessionsState {
  /// A state.
  const SessionsState({
    this.names = const [],
    this.byName = const {},
    this.isLoaded = false,
    this.error,
  });

  /// The sessions' names, in the core's order; new ones go last. The same
  /// list until a session comes or goes, so a list that shows them
  /// rebuilds only then.
  final List<String> names;

  /// Each session, by name.
  final Map<String, SessionDto> byName;

  /// Whether the core has listed them.
  final bool isLoaded;

  /// Why they couldn't be listed.
  final BridgeError? error;

  SessionsState _put(SessionDto session) => SessionsState(
    names: byName.containsKey(session.name) ? names : [...names, session.name],
    byName: {...byName, session.name: session},
    isLoaded: isLoaded,
    error: error,
  );

  SessionsState _without(String name) => byName.containsKey(name)
      ? SessionsState(
          names: [
            for (final known in names)
              if (known != name) known,
          ],
          byName: {...byName}..remove(name),
          isLoaded: isLoaded,
          error: error,
        )
      : this;
}

/// [session] with the status of [event]. Its unread counts stay: a status
/// change doesn't change them (spec M3-07).
SessionDto _withStatus(SessionDto session, UiEvent_SessionStatus event) =>
    SessionDto(
      serverId: session.serverId,
      name: session.name,
      status: event.status,
      statusData: event.statusData,
      statusAt: event.statusAt,
      meId: session.meId,
      mePushname: session.mePushname,
      metadata: session.metadata,
      color: session.color,
      lastActivityAt: session.lastActivityAt,
      unreadChats: session.unreadChats,
      unreadMessages: session.unreadMessages,
      unreadMentions: session.unreadMentions,
    );

/// The sessions of one server (`sessionsByServerProvider(serverId)`): the
/// core's list, then the `SessionUpsert`, `SessionStatus` and
/// `SessionRemoved` events of that server, which the [UiEventDispatcher]
/// routes here. It never lists them again.
@riverpod
class SessionsByServerNotifier extends _$SessionsByServerNotifier {
  /// Sessions removed before the list came: the list is older.
  final Set<String> _gone = {};

  /// Status changes that came before the list, of sessions not known yet.
  final Map<String, UiEvent_SessionStatus> _early = {};

  @override
  SessionsState build(String serverId) {
    if (ref.watch(coreStartErrorProvider) != null) {
      return const SessionsState();
    }
    // Listen first: a change while the list is read comes as an event.
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listener = dispatcher.listen(
      const UiEventKey(UiEventType.session),
      _onSession,
    );
    ref.onDispose(listener.dispose);
    unawaited(_load(ref.watch(coreApiProvider)));
    return const SessionsState();
  }

  Future<void> _load(CoreApi core) async {
    try {
      final listed = await core.listSessions(serverId: serverId);
      if (!ref.mounted) return;
      // What came as an event is newer than the list.
      final early = state;
      var next = const SessionsState(isLoaded: true);
      for (var session in listed) {
        if (_gone.contains(session.name)) continue;
        if (_early[session.name] case final status?) {
          session = _withStatus(session, status);
        }
        next = next._put(early.byName[session.name] ?? session);
      }
      for (final name in early.names) {
        next = next._put(early.byName[name]!);
      }
      _gone.clear();
      _early.clear();
      state = next;
    } on BridgeError catch (error) {
      if (ref.mounted) {
        state = SessionsState(
          names: state.names,
          byName: state.byName,
          error: error,
        );
      }
    }
  }

  void _onSession(UiEvent event) {
    switch (event) {
      case UiEvent_SessionUpsert(field0: final session)
          when session.serverId == serverId:
        _gone.remove(session.name);
        _early.remove(session.name);
        state = state._put(session);
      case final UiEvent_SessionStatus status
          when status.session.serverId == serverId:
        final name = status.session.name;
        final known = state.byName[name];
        if (known != null) {
          state = state._put(_withStatus(known, status));
        } else if (!state.isLoaded) {
          _early[name] = status;
        }
      case UiEvent_SessionRemoved(field0: final session)
          when session.serverId == serverId:
        if (!state.isLoaded) _gone.add(session.name);
        _early.remove(session.name);
        state = state._without(session.name);
      default:
        break;
    }
  }
}
