import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../state/servers.dart';
import 'server_card.dart';

/// One connection dot per server, for the navigation rail (spec M1-20, R9).
/// Nothing while there are no servers.
class ServerDots extends ConsumerWidget {
  /// The dots.
  const ServerDots({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final ids = ref.watch(serversProvider.select((servers) => servers.ids));
    if (ids.isEmpty) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(8, 0, 8, 12),
      child: Wrap(
        alignment: WrapAlignment.center,
        spacing: 8,
        runSpacing: 8,
        children: [
          for (final id in ids) _RailDot(key: ValueKey('rail-dot-$id'), id: id),
        ],
      ),
    );
  }
}

class _RailDot extends ConsumerWidget {
  const _RailDot({super.key, required this.id});

  final String id;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final server = ref.watch(
      serversProvider.select((servers) => servers.byId[id]),
    );
    if (server == null) return const SizedBox.shrink();
    final l10n = context.l10n;
    // Screen readers read the tooltip: the server's name and its state.
    return Tooltip(
      message: l10n.serversRailDotTooltip(
        server.name,
        connectionLabel(server.connection, l10n),
      ),
      child: ExcludeSemantics(
        child: ConnectionDot(connection: server.connection),
      ),
    );
  }
}
