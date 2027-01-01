import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../state/servers.dart';
import 'error_message.dart';

/// Asks before [server] is removed (spec M1-20, R8), then removes it through
/// [servers]. Cancel, Esc or a tap outside call nothing. When the core
/// can't remove it, a snack bar says why, and the server stays.
Future<void> confirmRemoveServer(
  BuildContext context,
  ServersNotifier servers,
  ServerDto server,
) async {
  final messenger = ScaffoldMessenger.maybeOf(context);
  final l10n = context.l10n;
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (_) => RemoveServerDialog(server: server),
  );
  if (confirmed != true) return;
  try {
    await servers.remove(server.id);
  } on Exception catch (error) {
    messenger?.showSnackBar(
      SnackBar(content: Text(describeServerError(asBridgeError(error), l10n))),
    );
  }
}

/// The question before a server is removed: it deletes the stored key and
/// the cached data on this device, and doesn't change the WAHA server. It
/// returns true when the user confirms.
class RemoveServerDialog extends StatelessWidget {
  /// The question about [server].
  const RemoveServerDialog({super.key, required this.server});

  /// The server.
  final ServerDto server;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final navigator = Navigator.of(context);
    return AlertDialog(
      title: Text(l10n.serversRemoveTitle(server.name)),
      content: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 420),
        child: Text(l10n.serversRemoveMessage),
      ),
      actions: [
        TextButton(
          onPressed: () => navigator.pop(false),
          child: Text(MaterialLocalizations.of(context).cancelButtonLabel),
        ),
        FilledButton(
          key: const ValueKey('remove-server-confirm'),
          style: FilledButton.styleFrom(
            backgroundColor: colors.crit,
            foregroundColor: colors.onAccent,
          ),
          onPressed: () => navigator.pop(true),
          child: Text(l10n.serversRemove),
        ),
      ],
    );
  }
}
