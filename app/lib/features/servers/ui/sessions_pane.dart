import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import '../data/server_info.dart';
import '../state/servers.dart';
import '../state/sessions.dart';
import 'edit_server_dialog.dart';
import 'error_message.dart';
import 'remove_server_dialog.dart';
import 'tone.dart';

/// How a session's status chip looks: its tone, whether it spins, and its
/// label.
typedef SessionChipStyle = ({
  Tone tone,
  bool busy,
  String Function(AppLocalizations l10n) label,
});

/// The chip of [status], as research sessions-auth-dashboard.md §2.1 has
/// it: `WORKING` ok, `STARTING` idle with a spinner, `SCAN_QR_CODE` and
/// `PASSKEY_*` warn as "Needs action", `FAILED` crit, `STOPPED` idle.
SessionChipStyle sessionChipStyle(SessionStatusDto status) => switch (status) {
  SessionStatusDto_Working() => (
    tone: Tone.ok,
    busy: false,
    label: (l10n) => l10n.serversSessionWorking,
  ),
  SessionStatusDto_Starting() => (
    tone: Tone.idle,
    busy: true,
    label: (l10n) => l10n.serversSessionStarting,
  ),
  SessionStatusDto_ScanQrCode() ||
  SessionStatusDto_PasskeyRequired() ||
  SessionStatusDto_PasskeyConfirmationRequired() => (
    tone: Tone.warn,
    busy: false,
    label: (l10n) => l10n.serversSessionNeedsAction,
  ),
  SessionStatusDto_Failed() => (
    tone: Tone.crit,
    busy: false,
    label: (l10n) => l10n.serversSessionFailed,
  ),
  SessionStatusDto_Stopped() => (
    tone: Tone.idle,
    busy: false,
    label: (l10n) => l10n.serversSessionStopped,
  ),
  SessionStatusDto_Unknown() => (
    tone: Tone.idle,
    busy: false,
    label: (l10n) => l10n.serversSessionUnknown,
  ),
};

/// The selected server's sessions, beside the list of servers (spec M1-20,
/// R2), under a header with the server's name and its Edit and Remove
/// buttons. Each row follows its own session's events.
class SessionsPane extends ConsumerWidget {
  /// The pane of the server [serverId].
  const SessionsPane({super.key, required this.serverId});

  /// The server's id.
  final String serverId;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final l10n = context.l10n;
    final name = ref.watch(
      serversProvider.select((servers) => servers.byId[serverId]?.name),
    );
    if (name == null) return const SizedBox.shrink();
    final sessions = sessionsByServerProvider(serverId);
    final names = ref.watch(sessions.select((state) => state.names));
    final isLoaded = ref.watch(sessions.select((state) => state.isLoaded));
    final error = ref.watch(sessions.select((state) => state.error));

    final Widget body;
    if (error != null) {
      body = Center(child: ErrorMessage(error: error));
    } else if (!isLoaded) {
      body = const SizedBox.shrink();
    } else if (names.isEmpty) {
      body = Center(
        child: Text(
          l10n.serversSessionsEmpty,
          style: text.bodyLarge?.copyWith(color: colors.ink2),
        ),
      );
    } else {
      body = ListView.builder(
        padding: const EdgeInsetsDirectional.symmetric(vertical: 8),
        itemCount: names.length,
        itemBuilder: (context, index) => SessionRow(
          key: ValueKey('session-row-$serverId/${names[index]}'),
          serverId: serverId,
          name: names[index],
        ),
      );
    }

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          padding: const EdgeInsetsDirectional.fromSTEB(20, 12, 12, 12),
          decoration: BoxDecoration(
            border: BorderDirectional(bottom: BorderSide(color: colors.line)),
          ),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: text.titleMedium?.copyWith(
                    color: colors.ink,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              TextButton.icon(
                key: const ValueKey('server-edit'),
                onPressed: () => _edit(context, ref),
                icon: const Icon(Icons.edit_outlined, size: 18),
                label: Text(l10n.serversEdit),
              ),
              const SizedBox(width: 4),
              TextButton.icon(
                key: const ValueKey('server-remove'),
                style: TextButton.styleFrom(foregroundColor: colors.crit),
                onPressed: () => _remove(context, ref),
                icon: const Icon(Icons.delete_outline, size: 18),
                label: Text(l10n.serversRemove),
              ),
            ],
          ),
        ),
        Expanded(child: body),
      ],
    );
  }

  void _edit(BuildContext context, WidgetRef ref) {
    final server = ref.read(serversProvider).byId[serverId];
    if (server == null) return;
    unawaited(
      showDialog<void>(
        context: context,
        builder: (_) => EditServerDialog(server: server),
      ),
    );
  }

  void _remove(BuildContext context, WidgetRef ref) {
    final server = ref.read(serversProvider).byId[serverId];
    if (server == null) return;
    unawaited(
      confirmRemoveServer(context, ref.read(serversProvider.notifier), server),
    );
  }
}

/// One session of a server: its name, its status chip, and the account's
/// push name and number. It rebuilds only when its own session changes.
class SessionRow extends ConsumerWidget {
  /// The row of the session [name] of the server [serverId].
  const SessionRow({super.key, required this.serverId, required this.name});

  /// The server's id.
  final String serverId;

  /// The session's name.
  final String name;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final session = ref.watch(
      sessionsByServerProvider(serverId)
          .select((sessions) => sessions.byName[name]),
    );
    if (session == null) return const SizedBox.shrink();
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final pushName = session.mePushname;
    final number = phoneNumberOf(session.meId);
    return Container(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 20,
        vertical: 10,
      ),
      decoration: BoxDecoration(
        border: BorderDirectional(bottom: BorderSide(color: colors.line)),
      ),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  session.name,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: text.bodyLarge?.copyWith(
                    color: colors.ink,
                    fontWeight: FontWeight.w600,
                  ),
                ),
                if (pushName != null || number != null) ...[
                  const SizedBox(height: 2),
                  Row(
                    children: [
                      if (pushName != null)
                        Flexible(
                          child: Text(
                            pushName,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: text.bodyMedium?.copyWith(
                              color: colors.ink2,
                            ),
                          ),
                        ),
                      if (pushName != null && number != null)
                        const SizedBox(width: 10),
                      if (number != null)
                        Text(
                          number,
                          // A number reads left to right in either direction.
                          textDirection: TextDirection.ltr,
                          style: TextStyle(
                            fontFamily: SwitchloftFonts.mono,
                            fontSize: 12,
                            color: colors.ink3,
                          ),
                        ),
                    ],
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(width: 12),
          SessionStatusChip(
            key: ValueKey('session-chip-$serverId/$name'),
            status: session.status,
          ),
        ],
      ),
    );
  }
}

/// A session's status as a colored chip (research §2.1), which screen
/// readers read as its label.
class SessionStatusChip extends StatelessWidget {
  /// The chip of [status].
  const SessionStatusChip({super.key, required this.status});

  /// The status.
  final SessionStatusDto status;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final style = sessionChipStyle(status);
    final color = style.tone.color(colors);
    final label = style.label(context.l10n);
    return Semantics(
      label: label,
      excludeSemantics: true,
      child: Container(
        padding: const EdgeInsetsDirectional.symmetric(
          horizontal: 10,
          vertical: 4,
        ),
        decoration: BoxDecoration(
          color: style.tone.soft(colors),
          borderRadius: const BorderRadius.all(Radius.circular(999)),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (style.busy)
              SizedBox.square(
                dimension: 10,
                child: CircularProgressIndicator(
                  strokeWidth: 1.5,
                  color: color,
                ),
              )
            else
              Container(
                width: 7,
                height: 7,
                decoration: BoxDecoration(color: color, shape: BoxShape.circle),
              ),
            const SizedBox(width: 6),
            Text(
              label,
              style: TextStyle(
                fontSize: 12,
                fontWeight: FontWeight.w600,
                color: style.tone.ink(colors),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
