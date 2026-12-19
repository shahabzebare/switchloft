import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/widgets/empty_state.dart';

/// The Servers screen: a placeholder until its task lands (spec M1-17, R3).
class ServersScreen extends StatelessWidget {
  /// The screen.
  const ServersScreen({super.key});

  @override
  Widget build(BuildContext context) => EmptyState(
    icon: Icons.dns_outlined,
    title: context.l10n.serversEmptyTitle,
    message: context.l10n.serversEmptyMessage,
  );
}
