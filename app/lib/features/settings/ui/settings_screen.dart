import 'package:material_ui/material_ui.dart';

import '../../../core/widgets/empty_state.dart';

/// The Settings screen: a placeholder until its task lands (spec M1-17, R3).
/// English until localization (#38).
class SettingsScreen extends StatelessWidget {
  /// The screen.
  const SettingsScreen({super.key});

  @override
  Widget build(BuildContext context) => const EmptyState(
    icon: Icons.settings_outlined,
    title: 'Settings',
    message: 'Appearance, language, notifications and privacy will show here.',
  );
}
