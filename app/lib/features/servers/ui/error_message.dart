import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';

/// Where WAHA's own API key is set (research sessions-auth-dashboard.md
/// §6.1, §11.2). Code, never translated.
const kWahaApiKeyVariable = 'WAHA_API_KEY';

/// The file that holds [kWahaApiKeyVariable] on the server.
const kWahaEnvFile = '.env';

/// The codes that have a message of their own (spec M1-20, R5). Every other
/// code gets [AppLocalizations.serversErrorOther], with the trace id.
const _explained = {
  ErrorCode.wrongKey,
  ErrorCode.needsSessionName,
  ErrorCode.scopedSessionNotFound,
  ErrorCode.unreachable,
  ErrorCode.tls,
  ErrorCode.notWaha,
  ErrorCode.alreadyAdded,
  ErrorCode.keyMissing,
};

/// What [error] means for a server, in [l10n]'s language: its own message
/// for the codes of a probe, and a generic one with the code for any other.
String describeServerError(BridgeError error, AppLocalizations l10n) =>
    switch (error.code) {
      ErrorCode.wrongKey => l10n.serversErrorWrongKey(
        kWahaApiKeyVariable,
        kWahaEnvFile,
      ),
      ErrorCode.needsSessionName => l10n.serversErrorNeedsSessionName,
      ErrorCode.scopedSessionNotFound => l10n.serversErrorScopedSessionNotFound,
      ErrorCode.unreachable => l10n.serversErrorUnreachable,
      ErrorCode.tls => l10n.serversErrorTls,
      ErrorCode.notWaha => l10n.serversErrorNotWaha,
      ErrorCode.alreadyAdded => l10n.serversErrorAlreadyAdded,
      ErrorCode.keyMissing => l10n.serversErrorKeyMissing,
      final code => l10n.serversErrorOther(code.name),
    };

/// [error] as a [BridgeError]. Anything else that a call throws is a bug in
/// the app, so it is [ErrorCode.internal].
BridgeError asBridgeError(Object error) => error is BridgeError
    ? error
    : BridgeError(code: ErrorCode.internal, message: '$error');

/// An error in a server dialog or pane: what it means, then, for a code
/// without its own message, the core's detail, and the trace id when the
/// server gave one. The detail and the trace id are in English, for bug
/// reports, and can be selected and copied.
class ErrorMessage extends StatelessWidget {
  /// The message of [error].
  const ErrorMessage({super.key, required this.error});

  /// The error.
  final BridgeError error;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    final traceId = error.traceId;
    final mono = TextStyle(
      fontFamily: SwitchloftFonts.mono,
      fontSize: 12,
      color: colors.ink2,
    );
    return Container(
      padding: const EdgeInsetsDirectional.all(12),
      decoration: BoxDecoration(
        color: colors.critSoft,
        borderRadius: const BorderRadius.all(Radius.circular(10)),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(Icons.error_outline, size: 20, color: colors.crit),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  describeServerError(error, l10n),
                  key: const ValueKey('server-error'),
                  style: TextStyle(color: colors.ink, fontSize: 14),
                ),
                if (!_explained.contains(error.code)) ...[
                  const SizedBox(height: 6),
                  SelectableText(
                    error.message,
                    textDirection: TextDirection.ltr,
                    style: mono,
                  ),
                ],
                if (traceId != null) ...[
                  const SizedBox(height: 4),
                  SelectableText(
                    l10n.serversErrorTraceId(traceId),
                    key: const ValueKey('server-error-trace'),
                    style: mono,
                  ),
                ],
              ],
            ),
          ),
        ],
      ),
    );
  }
}
