import 'package:material_ui/material_ui.dart';

import '../../../core/widgets/empty_state.dart';

/// The Sessions screen: a placeholder until its task lands (spec M1-17, R3).
/// English until localization (#38).
class SessionsScreen extends StatelessWidget {
  /// The screen.
  const SessionsScreen({super.key});

  @override
  Widget build(BuildContext context) => const EmptyState(
    icon: Icons.switch_account_outlined,
    title: 'No sessions yet',
    message:
        'Sessions from all your servers will show here, grouped by server.',
  );
}
