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
  /// [UiEvent_SessionRemoved], by [SessionRef].
  session,

  /// [UiEvent_ProbeProgress], by request id.
  probe,

  /// [UiEvent_Error]. Errors have no id.
  error,
}

/// Which events a handler gets: one [type], for one [id] or for every id.
@immutable
final class UiEventKey {
  /// The events of [type] about [id], or every event of [type] when [id] is
  /// null.
  const UiEventKey(this.type, [this.id]);

  /// The key of [event].
  factory UiEventKey.of(UiEvent event) => const UiEventKey(UiEventType.error);

  /// What the events are about.
  final UiEventType type;

  /// The thing they are about, or null for all of them.
  final Object? id;
}

/// Gets one event.
typedef UiEventHandler = void Function(UiEvent event);

/// A handler that [UiEventDispatcher.listen] registered.
final class UiEventListener {
  UiEventListener._();

  /// Whether [dispose] was called.
  bool get isDisposed => false;

  /// Stops the handler, at once: also for the rest of a batch.
  void dispose() {}
}

/// Routes the core's batches of events to the handlers registered for each
/// event's key (spec M1-17, R8; plan §5.2).
class UiEventDispatcher {
  /// Listens to [batches], once.
  UiEventDispatcher(Stream<UiEventBatch> batches);

  /// Calls [handler] for each event with [key].
  UiEventListener listen(UiEventKey key, UiEventHandler handler) =>
      UiEventListener._();

  /// Stops listening to the core.
  Future<void> dispose() async {}
}

/// The app's one [UiEventDispatcher].
@Riverpod(keepAlive: true)
UiEventDispatcher uiEventDispatcher(Ref ref) {
  final core = ref.watch(coreApiProvider);
  final dispatcher = UiEventDispatcher(core.uiEvents());
  ref.onDispose(() => unawaited(dispatcher.dispose()));
  return dispatcher;
}
