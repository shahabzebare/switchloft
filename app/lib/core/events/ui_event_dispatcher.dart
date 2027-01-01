import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../bridge/core_api.dart';
import '../bridge/core_providers.dart';

part 'ui_event_dispatcher.g.dart';

/// What a [UiEvent] is about.
enum UiEventType {
  /// [UiEvent_ServerChanged], by server id.
  server,

  /// [UiEvent_SessionUpsert], [UiEvent_SessionStatus] and
  /// [UiEvent_SessionRemoved], by [SessionRef]. One type for the three, so a
  /// session's handler gets them in the order the core sent them.
  session,

  /// [UiEvent_ProbeProgress], by request id.
  probe,

  /// [UiEvent_MediaReady], by the [MsgRef] of its message: one key for each
  /// of its files, so a bubble gets its original, thumbnail and preview
  /// (spec M3-12). Nothing listens yet: the media bubbles come with #77.
  media,

  /// [UiEvent_ChatChanged] and [UiEvent_ChatRemoved], by [ChatRef] (spec
  /// M3-09, R11). One type for the two, so a chat that went and came back
  /// in one batch is heard in that order. The inbox listens to the whole
  /// type.
  chat,

  /// [UiEvent_MessagesChanged], by [ChatRef] (spec M3-10, R10): which of a
  /// chat's messages changed. The thread of that chat listens.
  messages,

  /// [UiEvent_ContactAvatars], by [SessionRef] (spec M3-22, D7): people
  /// without a chat whose avatars changed. A group's drawer listens to its
  /// session.
  contactAvatars,

  /// [UiEvent_Error]. Errors have no id.
  error,
}

/// Which events a handler gets: one [type], for one [id] or for every id.
@immutable
final class UiEventKey {
  /// The events of [type] about [id], or every event of [type] when [id] is
  /// null.
  const UiEventKey(this.type, [this.id]);

  /// The key of [event]: its type and what it is about.
  factory UiEventKey.of(UiEvent event) => switch (event) {
    UiEvent_ServerChanged(:final field0) => UiEventKey(
      UiEventType.server,
      field0.id,
    ),
    UiEvent_SessionUpsert(:final field0) => UiEventKey(
      UiEventType.session,
      SessionRef(serverId: field0.serverId, name: field0.name),
    ),
    UiEvent_SessionStatus(:final session) => UiEventKey(
      UiEventType.session,
      session,
    ),
    UiEvent_SessionRemoved(:final field0) => UiEventKey(
      UiEventType.session,
      field0,
    ),
    UiEvent_ProbeProgress(:final requestId) => UiEventKey(
      UiEventType.probe,
      requestId,
    ),
    UiEvent_MediaReady(:final msg) => UiEventKey(UiEventType.media, msg),
    UiEvent_ChatChanged(:final chat) ||
    UiEvent_ChatRemoved(:final chat) => UiEventKey(UiEventType.chat, chat),
    UiEvent_MessagesChanged(:final chat) => UiEventKey(
      UiEventType.messages,
      chat,
    ),
    UiEvent_ContactAvatars(:final session) => UiEventKey(
      UiEventType.contactAvatars,
      session,
    ),
    UiEvent_Error() => const UiEventKey(UiEventType.error),
  };

  /// What the events are about.
  final UiEventType type;

  /// The thing they are about: a server id ([String]), a [SessionRef], a
  /// request id ([String]), a [MsgRef], a [ChatRef] (of a chat or of its
  /// messages) or, for contact avatars, a [SessionRef]. Null for all of
  /// them.
  final Object? id;

  @override
  bool operator ==(Object other) =>
      other is UiEventKey && other.type == type && other.id == id;

  @override
  int get hashCode => Object.hash(type, id);

  @override
  String toString() => 'UiEventKey(${type.name}, $id)';
}

/// Gets one event.
typedef UiEventHandler = void Function(UiEvent event);

/// A handler that [UiEventDispatcher.listen] registered.
final class UiEventListener {
  UiEventListener._(this._dispatcher, this.key, this._handler);

  final UiEventDispatcher _dispatcher;
  final UiEventHandler _handler;

  /// The events it gets.
  final UiEventKey key;

  /// Whether [dispose] was called.
  bool get isDisposed => _isDisposed;
  bool _isDisposed = false;

  /// Stops the handler, at once: it gets nothing more, also of the batch
  /// that is being routed. Calling it again does nothing.
  void dispose() {
    if (_isDisposed) return;
    _isDisposed = true;
    _dispatcher._remove(this);
  }
}

/// Routes the core's batches of events to the handlers registered for each
/// event's key (spec M1-17, R8; plan §5.2).
///
/// It listens to the core's stream once, for the whole app: a second
/// `CoreApi.uiEvents` call would end the first stream. Each event goes, in
/// the order of its batch, to the handlers of its key and to those of its
/// whole type. So a session's handler sees `SessionRemoved` and then
/// `SessionUpsert` when it went and came back in one batch, and may see
/// `SessionRemoved` twice (#36).
///
/// An event that no handler waits for is dropped. So register a handler
/// first, then read the list it updates: a change in between comes as an
/// event.
class UiEventDispatcher {
  /// Listens to [batches], once, until [dispose].
  UiEventDispatcher(Stream<UiEventBatch> batches) {
    _subscription = batches.listen(_route, onError: _routeError);
  }

  late final StreamSubscription<UiEventBatch> _subscription;
  final Map<UiEventKey, List<UiEventListener>> _listeners = {};

  /// Calls [handler] for each event with [key] (or, when [key] has no id,
  /// for each event of its type) until the returned listener is disposed.
  UiEventListener listen(UiEventKey key, UiEventHandler handler) {
    final listener = UiEventListener._(this, key, handler);
    (_listeners[key] ??= []).add(listener);
    return listener;
  }

  void _remove(UiEventListener listener) {
    final listeners = _listeners[listener.key];
    if (listeners == null) return;
    listeners.remove(listener);
    if (listeners.isEmpty) _listeners.remove(listener.key);
  }

  void _route(UiEventBatch batch) {
    for (final event in batch.events) {
      final key = UiEventKey.of(event);
      final wholeType = UiEventKey(key.type);
      // A copy: a handler may add or dispose listeners.
      final listeners = [
        ...?_listeners[key],
        if (key != wholeType) ...?_listeners[wholeType],
      ];
      for (final listener in listeners) {
        if (!listener.isDisposed) _call(listener, event);
      }
    }
  }

  /// The core sends what goes wrong as [UiEvent_Error]; an error on the
  /// stream itself goes the same way.
  void _routeError(Object error, StackTrace stackTrace) {
    final bridgeError = error is BridgeError
        ? error
        : BridgeError(
            code: ErrorCode.internal,
            message: 'the event stream failed: $error',
          );
    _route(UiEventBatch(events: [UiEvent.error(bridgeError)]));
  }

  /// Calls one handler. If it throws, the error is reported and the others
  /// still get the event.
  void _call(UiEventListener listener, UiEvent event) {
    try {
      listener._handler(event);
    } on Object catch (error, stackTrace) {
      FlutterError.reportError(
        FlutterErrorDetails(
          exception: error,
          stack: stackTrace,
          library: 'switchloft',
          context: ErrorDescription('while handling ${listener.key}'),
        ),
      );
    }
  }

  /// Stops listening to the core. The handlers get nothing more.
  Future<void> dispose() {
    _listeners.clear();
    return _subscription.cancel();
  }
}

/// The app's one [UiEventDispatcher], on the core's stream. When the core
/// didn't start, nothing is asked of it, so it gets no events.
@Riverpod(keepAlive: true)
UiEventDispatcher uiEventDispatcher(Ref ref) {
  final core = ref.watch(coreApiProvider);
  final started = ref.watch(coreStartErrorProvider) == null;
  final dispatcher = UiEventDispatcher(
    started ? core.uiEvents() : const Stream.empty(),
  );
  ref.onDispose(() => unawaited(dispatcher.dispose()));
  return dispatcher;
}
