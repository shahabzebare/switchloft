import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/bridge/core_providers.dart';
import '../../../core/l10n/l10n.dart';
import '../../../core/theme/theme.dart';
import '../../../core/widgets/empty_state.dart';
import '../../../spikes/spike_flags.dart';
import '../../../spikes/spikes_page.dart';
import '../../servers/state/servers.dart';
import '../../servers/ui/add_first_server.dart';

/// The Inbox screen: a placeholder until the inbox lands (spec M1-17, R3;
/// #72). Above its empty state, the wordmark and the tagline in the app's
/// language, in the theme's fonts: Arabic has no font of its own, so
/// Inter's fallback, Noto Sans Arabic, draws it.
///
/// Once the core has listed no servers, the empty state is the call to
/// action to add the first one (spec M1-20, R9).
class InboxScreen extends ConsumerWidget {
  /// The screen.
  const InboxScreen({super.key});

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
