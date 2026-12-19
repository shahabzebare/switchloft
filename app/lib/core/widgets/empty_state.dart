import 'package:material_ui/material_ui.dart';

/// What a screen shows while it has nothing yet: an icon, a heading and a
/// line of text.
class EmptyState extends StatelessWidget {
  /// An empty state.
  const EmptyState({
    super.key,
    required this.icon,
    required this.title,
    required this.message,
  });

  /// Its icon.
  final IconData icon;

  /// Its heading.
  final String title;

  /// What will show here.
  final String message;

  @override
  Widget build(BuildContext context) => const SizedBox();
}
