import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../bridge/core_api.dart';
import '../bridge/core_providers.dart';
import '../events/ui_event_dispatcher.dart';
import '../l10n/l10n.dart';
import '../theme/theme.dart';
import '../theme/tokens.dart';

part 'core_status.g.dart';

/// What the shell knows about the core: its servers, whether it has listed
/// them, and what went wrong (from spec M1-16, AC6).
@immutable
final class CoreStatus {
  /// A status.
  const CoreStatus({this.servers = const {}, this.isReady = false, this.error});

  /// The servers it knows, by id.
  final Map<String, ServerDto> servers;

  /// Whether the servers were listed.
  final bool isReady;

  /// What went wrong, if anything did.
  final Object? error;

  CoreStatus _copyWith({
    Map<String, ServerDto>? servers,
    bool? isReady,
    Object? error,
  }) => CoreStatus(
    servers: servers ?? this.servers,
    isReady: isReady ?? this.isReady,
    error: error ?? this.error,
  );
}

/// The core's status (`coreStatusProvider`): its first list of servers, then
/// the server and error events that the [UiEventDispatcher] routes to it.
@riverpod
class CoreStatusNotifier extends _$CoreStatusNotifier {
  @override
  CoreStatus build() {
    final startError = ref.watch(coreStartErrorProvider);
    if (startError != null) return CoreStatus(error: startError);

    // Listen first: a change while the list is read comes as an event.
    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listeners = [
      dispatcher.listen(const UiEventKey(UiEventType.server), _onServer),
      dispatcher.listen(const UiEventKey(UiEventType.error), _onError),
    ];
    ref.onDispose(() {
      for (final listener in listeners) {
        listener.dispose();
      }
    });
    unawaited(_load(ref.watch(coreApiProvider)));
    return const CoreStatus();
  }

  Future<void> _load(CoreApi core) async {
    try {
      final listed = await core.listServers();
      if (!ref.mounted) return;
      state = state._copyWith(
        // An event that came first is newer than the list: it wins.
        servers: {
          for (final server in listed) server.id: server,
          ...state.servers,
        },
        isReady: true,
      );
    } on BridgeError catch (error) {
      if (ref.mounted) state = state._copyWith(error: error);
    }
  }

  void _onServer(UiEvent event) {
    if (event case UiEvent_ServerChanged(field0: final server)) {
      state = state._copyWith(servers: {...state.servers, server.id: server});
    }
  }

  void _onError(UiEvent event) {
    if (event case UiEvent_Error(field0: final error)) {
      state = state._copyWith(error: error);
    }
  }
}

/// One line about the core at the bottom of the shell: how many servers it
/// has, or what went wrong. It shows that the bridge works until #40's
/// server screens say more. The core's error code and message stay as the
/// core gave them.
class CoreStatusBar extends ConsumerWidget {
  /// The line.
  const CoreStatusBar({super.key});

  /// Its height.
  static const double height = 28;

  static String _describe(CoreStatus status, AppLocalizations l10n) =>
      switch (status.error) {
        BridgeError(:final code, :final message) => l10n.coreError(
          code.name,
          message,
        ),
        final Object error => l10n.coreErrorOther('$error'),
        null when !status.isReady => l10n.coreStarting,
        null => l10n.coreReady(status.servers.length),
      };

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final status = ref.watch(coreStatusProvider);
    final colors = context.colors;
    return Container(
      height: height,
      padding: const EdgeInsetsDirectional.symmetric(horizontal: 12),
      alignment: AlignmentDirectional.centerStart,
      decoration: BoxDecoration(
        color: colors.surface2,
        border: BorderDirectional(top: BorderSide(color: colors.line)),
      ),
      child: Text(
        _describe(status, context.l10n),
        key: const ValueKey('core-status'),
        maxLines: 1,
        overflow: TextOverflow.ellipsis,
        style: TextStyle(
          fontFamily: SwitchloftFonts.mono,
          fontSize: 12,
          color: status.error == null ? colors.ink3 : colors.crit,
        ),
      ),
    );
  }
}
