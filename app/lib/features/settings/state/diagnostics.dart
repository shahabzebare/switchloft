import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../data/diagnostics_facts.dart';

part 'diagnostics.g.dart';

/// Whether the report has the servers' and sessions' names (spec M5-05,
/// R5). Off each time the page opens.
@riverpod
class DiagnosticsIncludeNames extends _$DiagnosticsIncludeNames {
  @override
  bool build() => false;

  /// Turns the names on or off.
  void set({required bool on}) => state = on;
}

/// No retry on its own: see [DiagnosticsReport].
Duration? _askOnce(int retryCount, Object error) => null;

/// The report the Diagnostics page shows, copies and saves (spec M5-05, R6),
/// for a UI in [uiLanguage] (such as `en`) and [uiDirection] (`ltr` or
/// `rtl`).
///
/// It is read from the core when the page opens, again when the names are
/// turned on or off, and again when a server changes or a session's status
/// does (R8): nothing asks on a timer, and a report that couldn't be built
/// isn't asked for again on its own: the page says so, with a button.
@Riverpod(retry: _askOnce)
class DiagnosticsReport extends _$DiagnosticsReport {
  @override
  Future<String> build(String uiLanguage, String uiDirection) async {
    final core = ref.watch(coreApiProvider);
    final includeNames = ref.watch(diagnosticsIncludeNamesProvider);
    final facts = ref.watch(platformFactsProvider);
    // Before the core is asked: a change in between comes as an event.
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listeners = [
      dispatcher.listen(const UiEventKey(UiEventType.server), _changed),
      dispatcher.listen(const UiEventKey(UiEventType.session), (event) {
        // Not every upsert: one comes with each unread message, and the
        // report has no unread counts.
        if (event is UiEvent_SessionStatus) _changed(event);
      }),
    ];
    ref.onDispose(() {
      for (final listener in listeners) {
        listener.dispose();
      }
    });
    return core.diagnosticsReport(
      includeNames: includeNames,
      app: DiagnosticsAppDto(
        flutterVersion: facts.flutterVersion,
        dartVersion: facts.dartVersion,
        os: facts.os,
        osVersion: facts.osVersion,
        cpuArch: facts.cpuArch,
        uiLanguage: uiLanguage,
        uiDirection: uiDirection,
      ),
    );
  }

  /// A server or a session's status changed: the report is read again.
  void _changed(UiEvent _) => ref.invalidateSelf();
}
