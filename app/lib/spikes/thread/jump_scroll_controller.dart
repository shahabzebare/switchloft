import 'package:flutter/foundation.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/widgets.dart';

// Spike code (P0-11, #12). #73 turns this into production code.

/// A [ScrollController] whose position starts at
/// `startAt(viewport height)`, kept inside the content (P0-11 R2).
///
/// The thread spike lays a jump out with the target at the centre of a
/// reversed scroll view, so the target's top edge sits at the bottom of the
/// viewport at offset 0. Starting at minus 0.7 of the viewport moves it to
/// the upper third. If there is less content below the target than that,
/// the start is clamped to the content's end, so the newest message sits at
/// the bottom and no blank space shows under it.
///
/// The clamp happens inside the first layout, from the scroll extents the
/// viewport reports: no item height is measured, and the first frame
/// already shows the final position. (An initial offset outside the content
/// would instead bounce back, animated.)
class JumpScrollController extends ScrollController {
  JumpScrollController({this.startAt});

  /// Where the first position starts, given the viewport's height. Null
  /// starts at 0, like a plain [ScrollController].
  final double Function(double viewportDimension)? startAt;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) => _StartingScrollPosition(
    physics: physics,
    context: context,
    oldPosition: oldPosition,
    debugLabel: debugLabel,
    startAt: startAt,
  );
}

class _StartingScrollPosition extends ScrollPositionWithSingleContext {
  _StartingScrollPosition({
    required super.physics,
    required super.context,
    super.oldPosition,
    super.debugLabel,
    this.startAt,
  }) : super(initialPixels: 0, keepScrollOffset: false);

  /// Cleared once the position is placed.
  double Function(double viewportDimension)? startAt;

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    if (startAt case final start?) {
      final wanted = clampDouble(
        start(viewportDimension),
        minScrollExtent,
        maxScrollExtent,
      );
      if (!nearEqual(wanted, pixels, precisionErrorTolerance)) {
        // Lay out again at the new offset. The extents may change once
        // more children are laid out there, so check again next time.
        correctPixels(wanted);
        return false;
      }
      startAt = null;
    }
    return super.applyContentDimensions(minScrollExtent, maxScrollExtent);
  }
}
