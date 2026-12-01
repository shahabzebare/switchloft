import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

// Spike code (P0-13, #14): flag emoji drawn three ways, for the owner's
// screenshots on Windows 10 and 11 (AC5), and for choosing the font (R5).

/// Flags with the system font alone, with the bundled bitmap (CBDT) flags
/// font, and with the bundled vector (COLRv1) one.
class EmojiFlagsPage extends StatelessWidget {
  const EmojiFlagsPage({super.key});

  /// Saudi Arabia, the United Kingdom, Iraq, then a few more, and England,
  /// a tag sequence that the flags-only fonts don't have.
  static const String flags =
      '🇸🇦 🇬🇧 🇮🇶 🇪🇬 🇦🇪 🇺🇸 🇯🇵 🏴󠁧󠁢󠁥󠁮󠁧󠁿';

  @override
  Widget build(BuildContext context) {
    final rows = [
      ('flags-system', 'System font only', <String>[]),
      (
        'flags-bitmap',
        'NotoColorEmojiFlags: bitmap (CBDT), the fallback font',
        ['NotoColorEmojiFlags'],
      ),
      (
        'flags-vector',
        'NotoColorEmojiFlagsColrv1: vector (COLRv1)',
        ['NotoColorEmojiFlagsColrv1'],
      ),
    ];
    return Scaffold(
      appBar: AppBar(title: const Text('Emoji flags (P0-13)')),
      body: ListView(
        padding: const EdgeInsets.all(24),
        children: [
          Text('Platform: ${defaultTargetPlatform.name}'),
          for (final (key, label, fallback) in rows) ...[
            const SizedBox(height: 24),
            Text(label, style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Text(
              flags,
              key: ValueKey(key),
              style: TextStyle(
                fontFamily: 'Inter',
                fontFamilyFallback: fallback,
                fontSize: 40,
              ),
            ),
          ],
        ],
      ),
    );
  }
}
