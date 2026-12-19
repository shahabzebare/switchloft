import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/theme/tokens.dart';
import '../data/server_info.dart';
import '../state/servers.dart';
import 'tone.dart';

/// The tone of a server's connection (spec M1-20, R1): `ok` when it is
/// connected, `warn` while it connects, `crit` when it can't connect until
/// the user acts, `idle` before anything tried.
Tone connectionTone(ConnectionDto connection) => switch (connection) {
  ConnectionDto_Connected() => Tone.ok,
  ConnectionDto_Connecting() || ConnectionDto_Reconnecting() => Tone.warn,
  ConnectionDto_AuthFailed() ||
  ConnectionDto_KeyMissing() ||
  ConnectionDto_KeyUnavailable() ||
  ConnectionDto_Unusable() => Tone.crit,
  ConnectionDto_NotStarted() => Tone.idle,
};

/// What [connection] is, in [l10n]'s language.
String connectionLabel(ConnectionDto connection, AppLocalizations l10n) =>
    switch (connection) {
      ConnectionDto_Connected() => l10n.serversConnectionConnected,
      ConnectionDto_Connecting() => l10n.serversConnectionConnecting,
      ConnectionDto_Reconnecting() => l10n.serversConnectionReconnecting,
      ConnectionDto_AuthFailed() => l10n.serversConnectionAuthFailed,
      ConnectionDto_KeyMissing() => l10n.serversConnectionKeyMissing,
      ConnectionDto_KeyUnavailable() => l10n.serversConnectionKeyUnavailable,
      ConnectionDto_Unusable() => l10n.serversConnectionUnusable,
      ConnectionDto_NotStarted() => l10n.serversConnectionNotStarted,
    };

/// A server's connection as a colored dot, which screen readers read as its
/// state.
class ConnectionDot extends StatelessWidget {
  /// A dot for [connection].
  const ConnectionDot({super.key, required this.connection, this.size = 10});

  /// The connection.
  final ConnectionDto connection;

  /// Its diameter.
  final double size;

  /// Its tone.
  Tone get tone => connectionTone(connection);

  @override
  Widget build(BuildContext context) => Semantics(
    label: connectionLabel(connection, context.l10n),
    child: Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        color: tone.color(context.colors),
        shape: BoxShape.circle,
      ),
    ),
  );
}

/// One server on the Servers screen (spec M1-20, R1): its connection dot,
/// name, host, engine, version, the tier of an old server, its session
/// count, and a badge when it is reached over plain http. It follows the
/// server's events.
class ServerCard extends ConsumerStatefulWidget {
  /// The card of the server [id].
  const ServerCard({
    super.key,
    required this.id,
    required this.isSelected,
    required this.onPressed,
  });

  /// The server's id.
  final String id;

  /// Whether its sessions show beside the list.
  final bool isSelected;

  /// Selects it.
  final VoidCallback onPressed;

  @override
  ConsumerState<ServerCard> createState() => _ServerCardState();
}

class _ServerCardState extends ConsumerState<ServerCard> {
  bool _isFocused = false;

  @override
  Widget build(BuildContext context) {
    final server = ref.watch(
      serversProvider.select((servers) => servers.byId[widget.id]),
    );
    if (server == null) return const SizedBox.shrink();
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final l10n = context.l10n;
    final tier = showsTier(server.version) ? tierName(server.tier) : null;
    final runs = [
      engineName(server.engine) ?? l10n.serversEngineUnknown,
      server.version ?? l10n.serversVersionUnknown,
      ?tier,
    ].join(' · ');
    final border = _isFocused
        ? BorderSide(color: colors.accent, width: 2)
        : BorderSide(color: widget.isSelected ? colors.accent : colors.line);

    return Semantics(
      button: true,
      selected: widget.isSelected,
      child: Material(
        color: widget.isSelected ? colors.accentSoft : colors.surface,
        shape: RoundedRectangleBorder(
          borderRadius: const BorderRadius.all(Radius.circular(12)),
          side: border,
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: widget.onPressed,
          onFocusChange: (focused) => setState(() => _isFocused = focused),
          hoverColor: colors.surface2,
          focusColor: colors.ink.withValues(alpha: 0),
          child: Padding(
            padding: const EdgeInsetsDirectional.fromSTEB(14, 12, 14, 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Tooltip(
                      message: connectionLabel(server.connection, l10n),
                      child: ExcludeSemantics(
                        child: ConnectionDot(connection: server.connection),
                      ),
                    ),
                    const SizedBox(width: 10),
                    Expanded(
                      child: Text(
                        server.name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: text.titleSmall?.copyWith(
                          color: colors.ink,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                    if (server.insecureHttp) const InsecureBadge(),
                  ],
                ),
                const SizedBox(height: 4),
                Text(
                  displayHost(server.baseUrl),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  // A host reads left to right in either direction.
                  textDirection: TextDirection.ltr,
                  style: TextStyle(
                    fontFamily: SwitchloftFonts.mono,
                    fontSize: 12,
                    color: colors.ink2,
                  ),
                ),
                const SizedBox(height: 8),
                Row(
                  children: [
                    Expanded(
                      child: Text(
                        runs,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: text.bodySmall?.copyWith(color: colors.ink3),
                      ),
                    ),
                    const SizedBox(width: 8),
                    Text(
                      l10n.serversSessionCount(server.sessionCount),
                      style: text.bodySmall?.copyWith(color: colors.ink3),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The badge of a server reached over plain http: the key and messages
/// cross the network unencrypted.
class InsecureBadge extends StatelessWidget {
  /// The badge.
  const InsecureBadge({super.key});

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final l10n = context.l10n;
    return Tooltip(
      message: l10n.serversInsecureTooltip,
      child: Container(
        padding: const EdgeInsetsDirectional.symmetric(
          horizontal: 8,
          vertical: 2,
        ),
        decoration: BoxDecoration(
          color: colors.warnSoft,
          borderRadius: const BorderRadius.all(Radius.circular(999)),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.lock_open, size: 12, color: colors.warn),
            const SizedBox(width: 4),
            Text(
              l10n.serversInsecureBadge,
              style: TextStyle(
                fontSize: 11,
                fontWeight: FontWeight.w600,
                color: colors.warn,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
