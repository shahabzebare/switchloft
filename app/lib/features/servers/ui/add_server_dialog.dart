import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/events/ui_event_dispatcher.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../data/server_info.dart';
import '../state/probe_rows.dart';
import '../state/servers.dart';
import 'error_message.dart';
import 'server_fields.dart';

/// Opens the add-server dialog over [context]. It returns the server that was
/// added, or null when the user cancelled.
Future<ServerDto?> showAddServerDialog(BuildContext context) =>
    showDialog<ServerDto>(
      context: context,
      builder: (_) => const AddServerDialog(),
    );

/// The add-server dialog (spec M1-20, R3 to R7): Server URL, API key and an
/// optional Name, then the probe's steps as the core reports them, and what
/// went wrong. Enter submits, Esc cancels, and the focus starts in the URL.
///
/// The key field is emptied at every submit, before the call, with its undo
/// history: the key is never shown again. The other inputs stay when the
/// call fails.
class AddServerDialog extends ConsumerStatefulWidget {
  /// The dialog.
  const AddServerDialog({super.key});

  @override
  ConsumerState<AddServerDialog> createState() => _AddServerDialogState();
}

class _AddServerDialogState extends ConsumerState<AddServerDialog>
    with ApiKeyFieldState<AddServerDialog> {
  final _url = TextEditingController();
  final _name = TextEditingController();
  final _session = TextEditingController();

  String? _urlError;
  String? _keyError;
  String? _sessionError;

  /// The server said the key reaches one session: its name is asked.
  bool _asksSessionName = false;

  /// Whether a call runs.
  bool _isRunning = false;

  /// Whether a call was made: the steps show from then on.
  bool _hasStarted = false;

  /// The newest step of the last call, from its `ProbeProgress` events.
  ProbeStepDto? _step;
  ProbeStateDto? _stepState;

  /// Why the last call failed.
  BridgeError? _error;

  /// The handler of the last call's steps.
  UiEventListener? _probe;

  @override
  void dispose() {
    _probe?.dispose();
    _url.dispose();
    _name.dispose();
    _session.dispose();
    super.dispose();
  }

  /// The rows' states. Once the call failed, the step that still showed as
  /// running is the one that failed: nothing runs after a failure.
  Map<ProbeRow, ProbeRowState> get _rows => {
    for (final MapEntry(key: row, value: state) in probeRowStates(
      _step,
      _stepState,
    ).entries)
      row: _error != null && state == ProbeRowState.running
          ? ProbeRowState.failed
          : state,
  };

  void _onProbe(UiEvent event) {
    if (!mounted) return;
    if (event case UiEvent_ProbeProgress(:final step, :final state)) {
      setState(() {
        _step = step;
        _stepState = state;
      });
    }
  }

  Future<void> _submit() async {
    if (_isRunning) return;
    final l10n = context.l10n;
    final key = apiKey.text;
    final session = _session.text.trim();
    setState(() {
      _urlError = _url.text.trim().isEmpty ? l10n.serversUrlRequired : null;
      _keyError = key.isEmpty ? l10n.serversKeyRequired : null;
      _sessionError = _asksSessionName && session.isEmpty
          ? l10n.serversSessionNameRequired
          : null;
    });
    if (_urlError != null || _keyError != null || _sessionError != null) {
      return;
    }

    // R7: the key leaves the field at once, and is never shown again.
    dropKey();
    final requestId = newRequestId();
    _probe?.dispose();
    // Before the call: its steps come as events.
    _probe = ref
        .read(uiEventDispatcherProvider)
        .listen(UiEventKey(UiEventType.probe, requestId), _onProbe);
    final servers = ref.read(serversProvider.notifier);
    final name = _name.text.trim();
    setState(() {
      _isRunning = true;
      _hasStarted = true;
      _error = null;
      _step = null;
      _stepState = null;
    });
    try {
      final server = await servers.add(
        AddServerInput(
          requestId: requestId,
          name: name.isEmpty ? null : name,
          baseUrl: _url.text,
          apiKey: key,
          sessionName: _asksSessionName ? session : null,
        ),
      );
      if (mounted) Navigator.of(context).pop(server);
    } on Exception catch (error) {
      if (!mounted) return;
      final bridgeError = asBridgeError(error);
      setState(() {
        _error = bridgeError;
        if (bridgeError.code == ErrorCode.needsSessionName) {
          _asksSessionName = true;
        }
      });
    } finally {
      // Also after a bug: the dialog never stays busy.
      if (mounted) setState(() => _isRunning = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final text = Theme.of(context).textTheme;
    final error = _error;
    void clearOnEdit(String? error, VoidCallback clear) {
      if (error != null) setState(clear);
    }

    return Dialog(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 480),
        child: SingleChildScrollView(
          padding: const EdgeInsetsDirectional.all(24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                l10n.serversAddTitle,
                style: text.titleLarge?.copyWith(color: context.colors.ink),
              ),
              const SizedBox(height: 20),
              TextField(
                key: const ValueKey('add-server-url'),
                controller: _url,
                autofocus: true,
                readOnly: _isRunning,
                keyboardType: TextInputType.url,
                autocorrect: false,
                enableSuggestions: false,
                textInputAction: TextInputAction.done,
                decoration: serverFieldDecoration(
                  context,
                  label: l10n.serversUrlLabel,
                  hint: l10n.serversUrlHint(kExampleServerUrl),
                  error: _urlError,
                ),
                onChanged: (_) =>
                    clearOnEdit(_urlError, () => _urlError = null),
                onSubmitted: (_) => _submit(),
              ),
              HttpWarning(url: _url),
              const SizedBox(height: 16),
              TextField(
                key: const ValueKey('add-server-key'),
                controller: apiKey,
                readOnly: _isRunning,
                obscureText: true,
                autocorrect: false,
                enableSuggestions: false,
                textInputAction: TextInputAction.done,
                decoration: serverFieldDecoration(
                  context,
                  label: l10n.serversKeyLabel,
                  error: _keyError,
                ),
                onChanged: (_) =>
                    clearOnEdit(_keyError, () => _keyError = null),
                onSubmitted: (_) => _submit(),
              ),
              const SizedBox(height: 16),
              TextField(
                key: const ValueKey('add-server-name'),
                controller: _name,
                readOnly: _isRunning,
                textInputAction: TextInputAction.done,
                decoration: serverFieldDecoration(
                  context,
                  label: l10n.serversNameLabel,
                ),
                onSubmitted: (_) => _submit(),
              ),
              if (_asksSessionName) ...[
                const SizedBox(height: 16),
                TextField(
                  key: const ValueKey('add-server-session'),
                  controller: _session,
                  readOnly: _isRunning,
                  autocorrect: false,
                  enableSuggestions: false,
                  textInputAction: TextInputAction.done,
                  decoration: serverFieldDecoration(
                    context,
                    label: l10n.serversSessionNameLabel,
                    error: _sessionError,
                  ),
                  onChanged: (_) =>
                      clearOnEdit(_sessionError, () => _sessionError = null),
                  onSubmitted: (_) => _submit(),
                ),
              ],
              if (_hasStarted) ...[
                const SizedBox(height: 20),
                ProbeSteps(states: _rows),
              ],
              if (error != null) ...[
                const SizedBox(height: 16),
                ErrorMessage(error: error),
              ],
              const SizedBox(height: 24),
              ServerDialogButtons(
                submitKey: const ValueKey('add-server-submit'),
                submitLabel: l10n.serversAddSubmit,
                isRunning: _isRunning,
                onSubmit: _submit,
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The probe's steps, one row each, in order (spec M1-20, R4).
class ProbeSteps extends StatelessWidget {
  /// The rows in [states].
  const ProbeSteps({super.key, required this.states});

  /// Each row's state.
  final Map<ProbeRow, ProbeRowState> states;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      for (final row in ProbeRow.values)
        ProbeStepRow(
          key: ValueKey(row),
          row: row,
          state: states[row] ?? ProbeRowState.pending,
        ),
    ],
  );
}

/// One step of the probe: an icon for its state, then its name. Screen
/// readers read the name and the state.
class ProbeStepRow extends StatelessWidget {
  /// The row [row], in [state].
  const ProbeStepRow({super.key, required this.row, required this.state});

  /// The step.
  final ProbeRow row;

  /// How far it got.
  final ProbeRowState state;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final (icon, color, stateLabel) = switch (state) {
      ProbeRowState.pending => (
        Icons.radio_button_unchecked,
        colors.ink3,
        l10n.serversStepPending,
      ),
      ProbeRowState.running => (null, colors.accent, l10n.serversStepRunning),
      ProbeRowState.done => (
        Icons.check_circle,
        colors.ok,
        l10n.serversStepDone,
      ),
      ProbeRowState.failed => (
        Icons.cancel,
        colors.crit,
        l10n.serversStepFailed,
      ),
    };
    return Semantics(
      label: row.label(l10n),
      value: stateLabel,
      excludeSemantics: true,
      child: Padding(
        padding: const EdgeInsetsDirectional.symmetric(vertical: 4),
        child: Row(
          children: [
            SizedBox.square(
              dimension: 18,
              child: icon == null
                  ? Padding(
                      padding: const EdgeInsetsDirectional.all(2),
                      child: CircularProgressIndicator(
                        strokeWidth: 2,
                        color: color,
                      ),
                    )
                  : Icon(icon, size: 18, color: color),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Text(
                row.label(l10n),
                style: TextStyle(
                  fontSize: 14,
                  color: state == ProbeRowState.pending
                      ? colors.ink3
                      : colors.ink,
                  fontWeight: state == ProbeRowState.running
                      ? FontWeight.w600
                      : FontWeight.w400,
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
