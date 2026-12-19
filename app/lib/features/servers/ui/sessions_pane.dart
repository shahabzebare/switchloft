import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import 'tone.dart';

/// Stub (red).
typedef SessionChipStyle = ({
  Tone tone,
  bool busy,
  String Function(AppLocalizations l10n) label,
});

/// Stub (red).
SessionChipStyle sessionChipStyle(SessionStatusDto status) =>
    (tone: Tone.idle, busy: false, label: (_) => '');

/// Stub (red).
class SessionStatusChip extends StatelessWidget {
  /// Stub.
  const SessionStatusChip({super.key, required this.status});

  /// Stub.
  final SessionStatusDto status;

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}
