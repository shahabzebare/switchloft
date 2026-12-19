import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';

/// The steps the add-server dialog shows while the core probes a server
/// (spec M1-20, R4), in order.
///
/// The core has six steps ([ProbeStepDto]); checking the URL
/// ([ProbeStepDto.normalize]) and the ping are one row, "reach the server".
enum ProbeRow {
  /// [ProbeStepDto.normalize], then [ProbeStepDto.ping].
  reach,

  /// [ProbeStepDto.version]: the key is checked here, and the version read.
  keyAndVersion,

  /// [ProbeStepDto.sessions].
  sessions,

  /// [ProbeStepDto.saveKey].
  saveKey,

  /// [ProbeStepDto.connect].
  connect;

  /// The row of [step].
  static ProbeRow of(ProbeStepDto step) => switch (step) {
    ProbeStepDto.normalize || ProbeStepDto.ping => reach,
    ProbeStepDto.version => keyAndVersion,
    ProbeStepDto.sessions => sessions,
    ProbeStepDto.saveKey => saveKey,
    ProbeStepDto.connect => connect,
  };

  /// Its name in [l10n]'s language.
  String label(AppLocalizations l10n) => switch (this) {
    reach => l10n.serversStepReach,
    keyAndVersion => l10n.serversStepKeyVersion,
    sessions => l10n.serversStepSessions,
    saveKey => l10n.serversStepSaveKey,
    connect => l10n.serversStepConnect,
  };
}

/// How far a [ProbeRow] got.
enum ProbeRowState {
  /// It hasn't started.
  pending,

  /// It runs now.
  running,

  /// It is done.
  done,

  /// It failed, and the call with it.
  failed,
}

/// The state of every row once [step] is in [state]: the newest step of a
/// call, as a `ProbeProgress` batch has it. Every step before it is done,
/// and every step after it waits. Before any step, every row waits.
Map<ProbeRow, ProbeRowState> probeRowStates(
  ProbeStepDto? step,
  ProbeStateDto? state,
) {
  final current = step == null ? null : ProbeRow.of(step);
  return {
    for (final row in ProbeRow.values)
      row: switch (current) {
        null => ProbeRowState.pending,
        _ when row.index < current.index => ProbeRowState.done,
        _ when row.index > current.index => ProbeRowState.pending,
        _ => switch (state) {
          ProbeStateDto.failed => ProbeRowState.failed,
          // The URL check is done, the ping comes next: the row still runs.
          ProbeStateDto.done when step == ProbeStepDto.normalize =>
            ProbeRowState.running,
          ProbeStateDto.done => ProbeRowState.done,
          ProbeStateDto.running || null => ProbeRowState.running,
        },
      },
  };
}
