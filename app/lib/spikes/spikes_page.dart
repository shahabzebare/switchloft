import 'package:material_ui/material_ui.dart';

import 'emoji/emoji_flags_page.dart';
import 'fixture_dir.dart';
import 'thread/thread_screen.dart';
import 'thread/thread_source.dart';

/// The Phase 0 spikes, opened from the placeholder home in debug builds and
/// builds made with `--dart-define=SPIKES=1` (spec P0-10, R10). Spike pages
/// are for measuring, so their strings aren't localized. #73 removes them.
class SpikesPage extends StatelessWidget {
  const SpikesPage({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('Spikes')),
      body: ListView(
        children: [
          ListTile(
            key: const ValueKey('spike-thread'),
            leading: const Icon(Icons.forum_outlined),
            title: const Text('Thread (P0-10)'),
            subtitle: const Text(
              'The 10k-message fixture chat: paging, bubbles, frame timings',
            ),
            onTap: () {
              // Look for the fixtures once, here: it opens a file, which
              // doesn't belong in build.
              final dir = findFixtureDir();
              final page = dir == null
                  ? const _NoFixture()
                  : ThreadSpikeScreen(source: BridgeThreadSource(dir));
              Navigator.of(context)
                  .push(MaterialPageRoute<void>(builder: (_) => page));
            },
          ),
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

class _NoFixture extends StatelessWidget {
  const _NoFixture();

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('Thread spike')),
      body: const Center(
        child: Padding(
          padding: EdgeInsets.all(24),
          child: Text(
            'No fixture chat found. Run `just fixtures`, then '
            '`just spike-thread`.',
            key: ValueKey('no-fixture'),
          ),
        ),
      ),
    );
  }
}
