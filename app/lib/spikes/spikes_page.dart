import 'package:material_ui/material_ui.dart';

import 'emoji/emoji_flags_page.dart';

/// The Phase 0 spikes that are still open, opened from the placeholder home
/// in debug builds and builds made with `--dart-define=SPIKES=1` (spec
/// P0-10, R10). Spike pages are for measuring, so their strings aren't
/// localized. The thread spike became the production thread (spec M3-10);
/// the emoji flags spike stays until #14 closes.
class SpikesPage extends StatelessWidget {
  const SpikesPage({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('Spikes')),
      body: ListView(
        children: [
          ListTile(
            key: const ValueKey('spike-emoji-flags'),
            leading: const Icon(Icons.flag_outlined),
            title: const Text('Emoji flags (P0-13)'),
            subtitle: const Text(
              'Flags with the system font and the two bundled flag fonts',
            ),
            onTap: () => Navigator.of(context).push(
              MaterialPageRoute<void>(builder: (_) => const EmojiFlagsPage()),
            ),
          ),
        ],
      ),
    );
  }
}
