import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import 'tone.dart';

/// Stub (red).
class ConnectionDot extends StatelessWidget {
  /// Stub.
  const ConnectionDot({super.key, required this.connection});

  /// Stub.
  final ConnectionDto connection;

  /// Stub.
  Tone get tone => Tone.idle;

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}
