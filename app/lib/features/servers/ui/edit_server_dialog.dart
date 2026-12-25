import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../state/servers.dart';
import 'error_message.dart';
import 'server_fields.dart';

/// The edit-server dialog (spec M1-20, R7): rename the server, move it to a
/// new URL, or give it a new key in an empty "Replace key" field. The
/// stored key is never shown. Only what changed is sent, and the key field
/// is emptied at every submit, with its undo history.
class EditServerDialog extends ConsumerStatefulWidget {
  /// The dialog for [server].
  const EditServerDialog({super.key, required this.server});

  /// The server as it was when the dialog opened.
  final ServerDto server;

  @override
  ConsumerState<EditServerDialog> createState() => _EditServerDialogState();
}

class _EditServerDialogState extends ConsumerState<EditServerDialog>
    with ApiKeyFieldState<EditServerDialog> {
  late final _name = TextEditingController(text: widget.server.name);
  late final _url = TextEditingController(text: widget.server.baseUrl);

  String? _urlError;
  bool _isRunning = false;
  BridgeError? _error;

  @override
  void dispose() {
    _name.dispose();
    _url.dispose();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_isRunning) return;
    final server = widget.server;
    final name = _name.text.trim();
    final url = _url.text;
    final key = apiKey.text;
    if (url.trim().isEmpty) {
      setState(() => _urlError = context.l10n.serversUrlRequired);
      return;
    }
    // R7: the key leaves the field at once, with its undo history, and is
    // never shown again.
    dropKey();
    final patch = ServerPatchInput(
      // A blank name gives the server its host as its name (the core).
      name: name == server.name ? null : name,
      baseUrl: url.trim() == server.baseUrl ? null : url,
      apiKey: key.isEmpty ? null : key,
    );
    final navigator = Navigator.of(context);
    if (patch.name == null && patch.baseUrl == null && patch.apiKey == null) {
      navigator.pop(server);
      return;
    }
    final servers = ref.read(serversProvider.notifier);
    setState(() {
      _isRunning = true;
      _error = null;
    });
    try {
      final updated = await servers.update(server.id, patch);
      if (mounted) navigator.pop(updated);
    } on Exception catch (error) {
      if (mounted) setState(() => _error = asBridgeError(error));
    } finally {
      if (mounted) setState(() => _isRunning = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l10n = context.l10n;
    final text = Theme.of(context).textTheme;
    final error = _error;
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
                l10n.serversEditTitle,
                style: text.titleLarge?.copyWith(color: context.colors.ink),
              ),
              const SizedBox(height: 20),
              TextField(
                key: const ValueKey('edit-server-name'),
                controller: _name,
                autofocus: true,
                readOnly: _isRunning,
                textInputAction: TextInputAction.done,
                decoration: serverFieldDecoration(
                  context,
                  label: l10n.serversEditNameLabel,
                ),
                onSubmitted: (_) => _submit(),
              ),
              const SizedBox(height: 16),
              TextField(
                key: const ValueKey('edit-server-url'),
                controller: _url,
                readOnly: _isRunning,
                keyboardType: TextInputType.url,
                autocorrect: false,
                enableSuggestions: false,
                textInputAction: TextInputAction.done,
                decoration: serverFieldDecoration(
                  context,
                  label: l10n.serversUrlLabel,
                  error: _urlError,
                ),
                onChanged: (_) {
                  if (_urlError != null) setState(() => _urlError = null);
                },
                onSubmitted: (_) => _submit(),
              ),
              HttpWarning(url: _url),
              const SizedBox(height: 16),
              TextField(
                key: const ValueKey('edit-server-key'),
                controller: apiKey,
                readOnly: _isRunning,
                obscureText: true,
                autocorrect: false,
                enableSuggestions: false,
                textInputAction: TextInputAction.done,
                decoration: serverFieldDecoration(
                  context,
                  label: l10n.serversReplaceKeyLabel,
                  helper: l10n.serversReplaceKeyHelper,
                ),
                onSubmitted: (_) => _submit(),
              ),
              if (error != null) ...[
                const SizedBox(height: 16),
                ErrorMessage(error: error),
              ],
              const SizedBox(height: 24),
              ServerDialogButtons(
                submitKey: const ValueKey('edit-server-submit'),
                submitLabel: l10n.serversSave,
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
