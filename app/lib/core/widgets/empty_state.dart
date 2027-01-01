import 'package:material_ui/material_ui.dart';

import '../theme/theme.dart';

/// What a screen shows while it has nothing yet: an icon, a heading and a
/// line of text, in the middle, and below them what to do about it, if
/// anything.
class EmptyState extends StatelessWidget {
  /// An empty state.
  const EmptyState({
    super.key,
    required this.icon,
    required this.title,
    required this.message,
    this.action,
  });

  /// Its icon.
  final IconData icon;

  /// Its heading.
  final String title;

  /// What will show here.
  final String message;

  /// A button that fills the screen, such as "Add server".
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final colors = context.colors;
    final text = Theme.of(context).textTheme;
    return Center(
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 420),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            DecoratedBox(
              decoration: BoxDecoration(
                color: colors.accentSoft,
                shape: BoxShape.circle,
              ),
              child: Padding(
                padding: const EdgeInsetsDirectional.all(16),
                child: Icon(icon, size: 32, color: colors.accent),
              ),
            ),
            const SizedBox(height: 16),
            Text(
              title,
              textAlign: TextAlign.center,
              style: text.headlineSmall?.copyWith(color: colors.ink),
            ),
            const SizedBox(height: 8),
            Text(
              message,
              textAlign: TextAlign.center,
              style: text.bodyLarge?.copyWith(color: colors.ink2),
            ),
            if (action case final action?) ...[
              const SizedBox(height: 20),
              action,
            ],
          ],
        ),
      ),
    );
  }
}
