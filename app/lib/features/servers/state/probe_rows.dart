import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';

/// Stub (red): spec M1-20, R4.
enum ProbeRow {
  /// Stub.
  reach,

  /// Stub.
  keyAndVersion,

  /// Stub.
  sessions,

  /// Stub.
  saveKey,

  /// Stub.
  connect;

  /// Stub.
  String label(AppLocalizations l10n) => '';
}

/// Stub (red).
enum ProbeRowState {
  /// Stub.
  pending,

  /// Stub.
  running,

  /// Stub.
  done,

  /// Stub.
  failed,
}

/// Stub (red).
Map<ProbeRow, ProbeRowState> probeRowStates(
  ProbeStepDto? step,
  ProbeStateDto? state,
) => {for (final row in ProbeRow.values) row: ProbeRowState.pending};
