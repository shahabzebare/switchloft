import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/widgets/empty_state.dart';
import 'add_server_dialog.dart';

/// The call to action of the Servers and Inbox screens while no server has
/// been added (spec M1-20, R9): it opens the add-server dialog.
class AddFirstServer extends StatelessWidget {
  /// The call to action.
  const AddFirstServer({super.key});

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    return EmptyState(
      icon: Icons.dns_outlined,
      title: l10n.serversAddFirstTitle,
      message: l10n.serversAddFirstMessage,
      action: FilledButton.icon(
        key: const ValueKey('add-first-server'),
        onPressed: () => showAddServerDialog(context),
        icon: const Icon(Icons.add),
        label: Text(l10n.serversAddServer),
      ),
    );
  }
}
