import 'package:material_ui/material_ui.dart';

// Spike code (P0-13, #14): flag emoji drawn three ways, for the owner's
// screenshots on Windows 10 and 11 (AC5).

/// Flags with the system font, the bitmap flags font and the vector one.
class EmojiFlagsPage extends StatelessWidget {
  const EmojiFlagsPage({super.key});

  @override
  Widget build(BuildContext context) =>
      Scaffold(appBar: AppBar(title: const Text('Emoji flags')));
}
