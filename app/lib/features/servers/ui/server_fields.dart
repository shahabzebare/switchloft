import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../data/server_info.dart';

/// An example of a server URL, for the URL field's hint. Not translated.
const kExampleServerUrl = 'https://waha.example.com';

/// The encrypted scheme the http warning suggests. Not translated.
const _https = 'https';

/// The look of a field in the server dialogs.
InputDecoration serverFieldDecoration(
  BuildContext context, {
  required String label,
  String? hint,
  String? helper,
  String? error,
}) {
  final colors = context.colors;
  OutlineInputBorder border(Color color, [double width = 1]) =>
      OutlineInputBorder(
        borderRadius: const BorderRadius.all(Radius.circular(10)),
        borderSide: BorderSide(color: color, width: width),
      );
  return InputDecoration(
    labelText: label,
    hintText: hint,
    helperText: helper,
    errorText: error,
    helperMaxLines: 2,
    errorMaxLines: 3,
    isDense: true,
    border: border(colors.line2),
    enabledBorder: border(colors.line2),
    focusedBorder: border(colors.accent, 2),
    errorBorder: border(colors.crit),
    focusedErrorBorder: border(colors.crit, 2),
  );
}

/// The warning under a URL field while it holds plain `http://` to a host
/// other than this computer (spec M1-20, R6). It follows the field as it is
/// typed.
class HttpWarning extends StatelessWidget {
  /// The warning for the URL in [url].
  const HttpWarning({super.key, required this.url});

  /// The URL field's text.
  final ValueListenable<TextEditingValue> url;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder(
    valueListenable: url,
    builder: (context, value, _) {
      if (!isInsecureHttpUrl(value.text)) return const SizedBox.shrink();
      final colors = context.colors;
      return Padding(
        padding: const EdgeInsetsDirectional.only(top: 8),
        child: Container(
          key: const ValueKey('http-warning'),
          padding: const EdgeInsetsDirectional.all(10),
          decoration: BoxDecoration(
            color: colors.warnSoft,
            borderRadius: const BorderRadius.all(Radius.circular(10)),
          ),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(Icons.lock_open, size: 18, color: colors.warn),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  context.l10n.serversHttpWarning(_https),
                  style: TextStyle(fontSize: 13, color: colors.ink),
                ),
              ),
            ],
          ),
        ),
      );
    },
  );
}

/// The Cancel and submit buttons at the end of a server dialog. [onSubmit]
/// is null while the dialog's call runs, which disables the button and
/// shows a spinner on it.
class ServerDialogButtons extends StatelessWidget {
  /// The buttons.
  const ServerDialogButtons({
    super.key,
    required this.submitKey,
    required this.submitLabel,
    required this.isRunning,
    required this.onSubmit,
  });

  /// The submit button's key.
  final Key submitKey;

  /// The submit button's label.
  final String submitLabel;

  /// Whether the call runs.
  final bool isRunning;

  /// Submits.
  final VoidCallback onSubmit;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    return Row(
      mainAxisAlignment: MainAxisAlignment.end,
      children: [
        TextButton(
          onPressed: () => Navigator.of(context).maybePop(),
          child: Text(MaterialLocalizations.of(context).cancelButtonLabel),
        ),
        const SizedBox(width: 8),
        FilledButton(
          key: submitKey,
          onPressed: isRunning ? null : onSubmit,
          child: isRunning
              ? SizedBox.square(
                  dimension: 16,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: colors.ink3,
                  ),
                )
              : Text(submitLabel),
        ),
      ],
    );
  }
}
