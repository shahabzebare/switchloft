import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_api.dart';
import '../../../core/bridge/core_providers.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/widgets/empty_state.dart';
import '../../../spikes/spike_flags.dart';
import '../../../spikes/spikes_page.dart';
import '../../servers/state/servers.dart';
import '../../servers/ui/add_first_server.dart';
import '../../thread/ui/jump_to_date.dart';
import '../../thread/ui/thread_view.dart';
import '../state/inbox_controller.dart';

/// The thread area of the Inbox screen (spec M3-09, R1): the open chat's
/// header (its name, the jump to a date and the details toggle) over its
/// thread (spec M3-10), or, with no chat open, the wordmark, the tagline
/// and the empty state.
class ThreadArea extends ConsumerWidget {
  /// The area. [onToggleDrawer] opens or closes the details drawer, which is
  /// [drawerOpen] now.
  const ThreadArea({
    super.key = const ValueKey('thread-area'),
    required this.drawerOpen,
    required this.onToggleDrawer,
  });

  /// Whether the details drawer is open.
  final bool drawerOpen;

  /// Opens or closes the details drawer.
  final VoidCallback onToggleDrawer;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final open = ref.watch(inboxControllerProvider.select((s) => s.open));
    if (open == null) return const _NoChatOpen();
    final row = ref.watch(inboxControllerProvider.select((s) => s.peek(open)));
    if (row == null) {
      ref.read(inboxControllerProvider.notifier).want(open);
    }
    final colors = context.colors;
    final l10n = context.l10n;
    return ColoredBox(
      color: colors.chatBg,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Container(
            height: 56,
            padding: const EdgeInsetsDirectional.only(start: 16, end: 8),
            decoration: BoxDecoration(
              color: colors.surface2,
              border: Border(bottom: BorderSide(color: colors.line)),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    row?.displayName ?? open.chatId,
                    key: const ValueKey('thread-title'),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: Theme.of(context).textTheme.titleMedium
                        ?.copyWith(color: colors.ink),
                  ),
                ),
                JumpToDate(chat: open),
                IconButton(
                  key: const ValueKey('details-toggle'),
                  tooltip: drawerOpen
                      ? l10n.inboxHideDetails
                      : l10n.inboxShowDetails,
                  isSelected: drawerOpen,
                  onPressed: onToggleDrawer,
                  icon: Icon(Icons.info_outline, color: colors.ink2),
                  selectedIcon: Icon(Icons.info, color: colors.accent),
                ),
              ],
            ),
          ),
          Expanded(
            child: ThreadView(
              // Not the chat row's key: a new thread for each chat.
              key: ValueKey<(String, ChatRef)>(('thread', open)),
              chat: open,
              group: row?.kind == ChatKindDto.group,
            ),
          ),
        ],
      ),
    );
  }
}

/// No chat is open: the wordmark and the tagline in the app's language, in
/// the theme's fonts (spec M1-17, R6), over the empty state, and the
/// Spikes entry of debug builds. Arabic has no font of its own, so Inter's
/// fallback, Noto Sans Arabic, draws it.
///
/// Once the core has listed no servers, the empty state is the call to
/// action to add the first one (spec M1-20, R9).
class _NoChatOpen extends ConsumerWidget {
  const _NoChatOpen();

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final l10n = context.l10n;
    final hasNoServers =
        ref.watch(coreStartErrorProvider) == null &&
        ref.watch(
          serversProvider.select(
            (servers) => servers.isLoaded && servers.ids.isEmpty,
          ),
        );
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsetsDirectional.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              l10n.appName,
              key: const ValueKey('wordmark'),
              style: text.displaySmall?.copyWith(
                color: colors.ink,
                letterSpacing: -0.7,
              ),
            ),
            const SizedBox(height: 8),
            Text(
              l10n.tagline,
              key: const ValueKey('tagline'),
              style: text.titleMedium?.copyWith(color: colors.ink2),
            ),
            const SizedBox(height: 48),
            if (hasNoServers)
              const AddFirstServer()
            else
              EmptyState(
                icon: Icons.forum_outlined,
                title: l10n.inboxEmptyTitle,
                message: l10n.inboxEmptyMessage,
              ),
            if (ref.watch(showSpikesProvider)) ...[
              const SizedBox(height: 24),
              TextButton.icon(
                key: const ValueKey('spikes'),
                // Over the whole window, shell included.
                onPressed: () =>
                    Navigator.of(context, rootNavigator: true).push(
                      MaterialPageRoute<void>(
                        builder: (_) => const SpikesPage(),
                      ),
                    ),
                icon: const Icon(Icons.science_outlined),
                label: Text(l10n.spikesEntry),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
