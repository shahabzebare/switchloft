import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/widgets/empty_state.dart';

/// The Sessions screen: a placeholder until its task lands (spec M1-17, R3).
class SessionsScreen extends StatelessWidget {
  /// The screen.
  const SessionsScreen({super.key});

  @override
  Widget build(BuildContext context) => EmptyState(
    icon: Icons.switch_account_outlined,
    title: context.l10n.sessionsEmptyTitle,
    message: context.l10n.sessionsEmptyMessage,
  );
}
