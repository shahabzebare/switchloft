import 'package:flutter/foundation.dart';
import 'package:flutter/physics.dart';
import 'package:flutter/widgets.dart';

/// The thread's scroll controller (spec M3-10; P0-11's
/// `JumpScrollController`): a position that can be told, before a layout,
/// where to be once that layout knows the new slivers' extents. It is the
/// same position all along, so a drag or a fling goes on through it.
///
/// - [placeAt]: a place given by the viewport's height, kept inside the
///   content: after a jump, and at the bottom for a new window.
/// - [shiftBy]: a move by an amount, for a re-anchor (R9): the slivers are
///   built around a new centre, and the content keeps its place on screen.
/// - [stickToBottom]: back to the bottom once new messages went there (R6).
///
/// All three happen inside the layout, from the scroll extents the
/// viewport reports: no frame shows the content at the old position.
class ThreadScrollController extends ScrollController {
  /// A controller.
  ThreadScrollController() : super(keepScrollOffset: false);

  _ThreadPosition? get _thread =>
      hasClients ? position as _ThreadPosition : null;

  /// At the next layout, goes to `at(viewport height)`, kept inside the
  /// content. Before the first layout this is where the position starts.
  void placeAt(double Function(double viewportDimension) at) {
    final position = _thread;
    if (position == null) {
      _pendingPlace = at;
    } else {
      position.place = at;
    }
  }

  /// At the next layout, moves by [delta], wherever the content is.
  void shiftBy(double delta) => _thread?.shift += delta;

  /// At the next layout, goes to the bottom (the newest message).
  void stickToBottom() => _thread?.stick = true;

  double Function(double)? _pendingPlace;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) {
    final place = _pendingPlace;
    _pendingPlace = null;
    return _ThreadPosition(
      physics: physics,
      context: context,
      oldPosition: oldPosition,
      debugLabel: debugLabel,
    )..place = place;
  }
}

class _ThreadPosition extends ScrollPositionWithSingleContext {
  _ThreadPosition({
    required super.physics,
    required super.context,
    super.oldPosition,
    super.debugLabel,
  }) : super(initialPixels: 0, keepScrollOffset: false);

  /// Cleared once the position is placed.
  double Function(double viewportDimension)? place;

  /// Applied before the slivers are laid out, then cleared.
  double shift = 0;

  /// Cleared once at the bottom.
  bool stick = false;

  @override
  bool applyViewportDimension(double viewportDimension) {
    final changed = super.applyViewportDimension(viewportDimension);
    if (shift != 0) {
      // Before the slivers lay out: they lay out at the moved offset at
      // once. A fling restarts from here, as the dimensions change.
      correctPixels(pixels + shift);
      shift = 0;
    }
    return changed;
  }

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    if (place case final at?) {
      final wanted = clampDouble(
        at(viewportDimension),
        minScrollExtent,
        maxScrollExtent,
      );
      if (!nearEqual(wanted, pixels, precisionErrorTolerance)) {
        // Lay out again at the new offset. The extents may change once
        // more children are laid out there, so check again next time.
        correctPixels(wanted);
        return false;
      }
      place = null;
    } else if (stick) {
      if (!nearEqual(minScrollExtent, pixels, precisionErrorTolerance)) {
        correctPixels(minScrollExtent);
        return false;
      }
      stick = false;
    }
    return super.applyContentDimensions(minScrollExtent, maxScrollExtent);
  }
}
