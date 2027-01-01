import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_providers.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/widgets/empty_state.dart';
import '../state/servers.dart';
import 'add_first_server.dart';
import 'add_server_dialog.dart';
import 'error_message.dart';
import 'server_card.dart';
import 'sessions_pane.dart';

/// The Servers screen (spec M1-20): a card per server, and beside the cards
/// the sessions of the selected one. With no servers, the call to action to
/// add the first. Everything follows the core's events.
class ServersScreen extends ConsumerStatefulWidget {
  /// The screen.
  const ServersScreen({super.key});

  /// The width of the list of cards.
  static const double listWidth = 340;

  @override
  ConsumerState<ServersScreen> createState() => _ServersScreenState();
}

class _ServersScreenState extends ConsumerState<ServersScreen> {
  /// The server whose sessions show, if one is selected.
  String? _selected;

  Future<void> _add() async {
    final server = await showAddServerDialog(context);
    if (server != null && mounted) setState(() => _selected = server.id);
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final colors = context.colors;
    if (ref.watch(coreStartErrorProvider) != null) {
      // The line at the bottom of the shell says why.
      return EmptyState(
        icon: Icons.dns_outlined,
        title: l10n.serversEmptyTitle,
        message: l10n.serversEmptyMessage,
      );
    }
    final ids = ref.watch(serversProvider.select((servers) => servers.ids));
    final isLoaded = ref.watch(
      serversProvider.select((servers) => servers.isLoaded),
    );
    final error = ref.watch(serversProvider.select((servers) => servers.error));
    if (ids.isEmpty) {
      if (error != null) {
        return Center(
          child: Padding(
            padding: const EdgeInsetsDirectional.all(24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 480),
              child: ErrorMessage(error: error),
            ),
          ),
        );
      }
      // Nothing until the list is there, so the call to action never
      // flashes before the servers.
      if (!isLoaded) return const SizedBox.shrink();
      return const AddFirstServer();
    }

    final selected = ids.contains(_selected) ? _selected : null;
    final text = Theme.of(context).textTheme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsetsDirectional.fromSTEB(20, 14, 16, 14),
          decoration: BoxDecoration(
            border: BorderDirectional(bottom: BorderSide(color: colors.line)),
          ),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  l10n.navServers,
                  style: text.headlineSmall?.copyWith(color: colors.ink),
                ),
              ),
              FilledButton.icon(
                key: const ValueKey('servers-add'),
                onPressed: _add,
                icon: const Icon(Icons.add),
                label: Text(l10n.serversAddServer),
              ),
            ],
          ),
        ),
        Expanded(
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SizedBox(
                width: ServersScreen.listWidth,
                child: FocusTraversalGroup(
                  child: ListView.builder(
                    padding: const EdgeInsetsDirectional.all(12),
                    itemCount: ids.length,
                    itemBuilder: (context, index) {
                      final id = ids[index];
                      return Padding(
                        key: ValueKey(id),
                        padding: const EdgeInsetsDirectional.only(bottom: 10),
                        child: ServerCard(
                          key: ValueKey('server-card-$id'),
                          id: id,
                          isSelected: id == selected,
                          onPressed: () => setState(() => _selected = id),
                        ),
                      );
                    },
                  ),
                ),
              ),
              VerticalDivider(width: 1, color: colors.line),
              Expanded(
                child: selected == null
                    ? Center(
                        child: Text(
                          l10n.serversSelectHint,
                          style: text.bodyLarge?.copyWith(color: colors.ink2),
                        ),
                      )
                    : SessionsPane(key: ValueKey(selected), serverId: selected),
              ),
            ],
          ),
        ),
      ],
    );
  }
}
