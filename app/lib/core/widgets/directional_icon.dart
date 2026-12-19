import 'package:material_ui/material_ui.dart';

/// An icon that points along the reading direction. Stub (spec M1-18, R6).
class DirectionalIcon extends StatelessWidget {
  /// A Material icon.
  const DirectionalIcon(
    IconData this.icon, {
    super.key,
    this.size,
    this.color,
    this.semanticLabel,
  }) : child = null;

  /// Any other icon, such as an SVG picture.
  const DirectionalIcon.custom(Widget this.child, {super.key})
    : icon = null,
      size = null,
      color = null,
      semanticLabel = null;

  /// The Material icon.
  final IconData? icon;

  /// Its size.
  final double? size;

  /// Its color.
  final Color? color;

  /// Its label for screen readers.
  final String? semanticLabel;

  /// The other icon.
  final Widget? child;

  @override
  Widget build(BuildContext context) =>
      child ??
      Icon(icon, size: size, color: color, semanticLabel: semanticLabel);
}
