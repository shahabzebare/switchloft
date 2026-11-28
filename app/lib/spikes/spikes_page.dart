import 'package:material_ui/material_ui.dart';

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
            onTap: () => Navigator.of(context).push(
              MaterialPageRoute<void>(builder: (_) => const _ThreadSpike()),
            ),
          ),
        ],
      ),
    );
  }
}

class _ThreadSpike extends StatelessWidget {
  const _ThreadSpike();

  @override
  Widget build(BuildContext context) {
    final dir = findFixtureDir();
    if (dir == null) {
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
    return ThreadSpikeScreen(source: BridgeThreadSource(dir));
  }
}
