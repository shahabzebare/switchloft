import 'package:material_ui/material_ui.dart';

import '../../../core/widgets/empty_state.dart';

/// The Servers screen: a placeholder until its task lands (spec M1-17, R3).
/// English until localization (#38).
class ServersScreen extends StatelessWidget {
  /// The screen.
  const ServersScreen({super.key});

  @override
  Widget build(BuildContext context) => const EmptyState(
    icon: Icons.dns_outlined,
    title: 'No servers yet',
    message: 'The WAHA servers you add will show here, with their health.',
  );
}
