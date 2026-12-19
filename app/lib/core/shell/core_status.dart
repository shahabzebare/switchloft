import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

import '../../features/servers/state/servers.dart';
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

/// The core's status (`coreStatusProvider`): the servers as
/// `serversProvider` has them (its list, then the server events; spec
/// M1-20), and the error events that the [UiEventDispatcher] routes here.
@riverpod
class CoreStatusNotifier extends _$CoreStatusNotifier {
  @override
  CoreStatus build() {
    final startError = ref.watch(coreStartErrorProvider);
    if (startError != null) return CoreStatus(error: startError);

    final dispatcher = ref.watch(uiEventDispatcherProvider);
    final listener = dispatcher.listen(
      const UiEventKey(UiEventType.error),
      _onError,
    );
    ref.onDispose(listener.dispose);
    // A removed server leaves serversProvider, so it leaves here too.
    ref.listen(serversProvider, (_, servers) => state = _with(state, servers));
    return _with(const CoreStatus(), ref.read(serversProvider));
  }

  static CoreStatus _with(CoreStatus status, ServersState servers) =>
      status._copyWith(
        servers: servers.byId,
        isReady: servers.isLoaded,
        error: servers.error,
      );

  void _onError(UiEvent event) {
    if (event case UiEvent_Error(field0: final error)) {
      state = state._copyWith(error: error);
    }
  }
}

/// One line about the core at the bottom of the shell: how many servers it
/// has, or what went wrong. The core's error code and message stay as the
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
