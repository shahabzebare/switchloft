import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/widgets/empty_state.dart';

/// The Settings screen: a placeholder until its task lands (spec M1-17, R3).
class SettingsScreen extends StatelessWidget {
  /// The screen.
  const SettingsScreen({super.key});

  @override
  Widget build(BuildContext context) => EmptyState(
    icon: Icons.settings_outlined,
    title: context.l10n.settingsTitle,
    message: context.l10n.settingsEmptyMessage,
  );
}
