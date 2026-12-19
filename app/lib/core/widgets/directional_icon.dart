import 'package:material_ui/material_ui.dart';

/// An icon that points along the reading direction (spec M1-18, R6; plan
/// §5.5): back, forward, chevrons, send and reply. In a right-to-left layout
/// it is mirrored, so "back" points right and "send" points left.
///
/// Use it for every direction-bearing icon:
///
/// - A Material icon: `DirectionalIcon(Icons.arrow_back)`. Icons such as
///   [Icons.arrow_back] that have [IconData.matchTextDirection] already
///   mirror themselves; this mirrors the others, never one twice.
/// - Any other icon, such as an SVG picture:
///   `DirectionalIcon.custom(SvgPicture.asset('…'))`.
///
/// Icons whose meaning has no direction (a gear, a bell) don't need it.
class DirectionalIcon extends StatelessWidget {
  /// A Material icon, as [Icon] draws it.
  const DirectionalIcon(
    IconData this.icon, {
    super.key,
    this.size,
    this.color,
    this.semanticLabel,
  }) : child = null;

  /// Any other icon, such as an SVG picture, drawn by [child].
  const DirectionalIcon.custom(Widget this.child, {super.key})
    : icon = null,
      size = null,
      color = null,
      semanticLabel = null;

  /// The Material icon, if it is one.
  final IconData? icon;

  /// The Material icon's size; [Icon]'s default when null.
  final double? size;

  /// The Material icon's color; [Icon]'s default when null.
  final Color? color;

  /// The Material icon's label for screen readers.
  final String? semanticLabel;

  /// The other icon, if it is one.
  final Widget? child;

  @override
  Widget build(BuildContext context) {
    final icon = this.icon;
    final drawn =
        child ??
        Icon(icon, size: size, color: color, semanticLabel: semanticLabel);
    // Icon mirrors an icon with matchTextDirection itself.
    final mirrorsItself = icon != null && icon.matchTextDirection;
    final rtl = Directionality.of(context) == TextDirection.rtl;
    // Always a Transform, so a change of direction keeps the icon's state.
    return Transform.flip(flipX: rtl && !mirrorsItself, child: drawn);
  }
}
