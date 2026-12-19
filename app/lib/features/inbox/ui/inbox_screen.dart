import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../core/theme/theme.dart';
import '../../../core/widgets/empty_state.dart';
import '../../../spikes/spike_flags.dart';
import '../../../spikes/spikes_page.dart';

/// The Inbox screen: a placeholder until the inbox lands (spec M1-17, R3;
/// #72). Above its empty state, the wordmark and the tagline in English and
/// Arabic, in the theme's fonts: the Arabic line has no font of its own, so
/// Inter's fallback, Noto Sans Arabic, draws it. English until localization
/// (#38).
class InboxScreen extends ConsumerWidget {
  /// The screen.
  const InboxScreen({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    final tagline = text.titleMedium?.copyWith(color: colors.ink2);
    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsetsDirectional.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              'Switchloft',
              key: const ValueKey('wordmark'),
              style: text.displaySmall?.copyWith(
                color: colors.ink,
                letterSpacing: -0.7,
              ),
            ),
            const SizedBox(height: 8),
            Text(
              'All your sessions under one roof.',
              key: const ValueKey('tagline'),
              style: tagline,
            ),
            const SizedBox(height: 4),
            Text(
              'كل جلساتك تحت سقف واحد.',
              key: const ValueKey('tagline-ar'),
              textDirection: TextDirection.rtl,
              style: tagline,
            ),
            const SizedBox(height: 48),
            const EmptyState(
              icon: Icons.forum_outlined,
              title: 'No chats yet',
              message: 'Chats from all your sessions will show here.',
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
                label: const Text('Spikes'),
              ),
            ],
          ],
        ),
      ),
    );
  }
}
