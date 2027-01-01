import 'dart:async';

import 'package:material_ui/material_ui.dart';

/// How long scrolling must have stopped before a list says which rows show
/// (spec M3-17, R2).
const Duration visibleRowsSettle = Duration(milliseconds: 200);

/// Says which rows of a list of rows [itemExtent] high show, once its
/// scrolling has stopped for [settle] (spec M3-17, R2): after it is first
/// laid out, after each scroll, when its [rows] change (as when a chat moves
/// up into view) and when it gets taller or shorter. A list that keeps
/// scrolling says nothing until it stops. The inbox, the contacts
/// directory and a group's members ask for their rows' avatars with it.
class VisibleRows extends StatefulWidget {
  /// Reports the rows of [child], a list that [controller] scrolls.
  const VisibleRows({
    super.key,
    required this.controller,
    required this.itemExtent,
    required this.itemCount,
    required this.rows,
    required this.onVisible,
    required this.child,
    this.settle = visibleRowsSettle,
  });

  /// The list's controller, which says where it is.
  final ScrollController controller;

  /// Each row's height.
  final double itemExtent;

  /// How many rows the list has.
  final int itemCount;

  /// What the list shows, such as its list of chats: a new one, even of the
  /// same length, reports again.
  final Object? rows;

  /// Gets the first row that shows and the row after the last one.
  final void Function(int start, int end) onVisible;

  /// How long scrolling must have stopped.
  final Duration settle;

  /// The list.
  final Widget child;

  @override
  State<VisibleRows> createState() => _VisibleRowsState();
}

class _VisibleRowsState extends State<VisibleRows> {
  Timer? _timer;

  /// The height the list was last laid out in.
  double? _height;

  @override
  void initState() {
    super.initState();
    _soon();
  }

  @override
  void didUpdateWidget(VisibleRows old) {
    super.didUpdateWidget(old);
    if (old.itemCount != widget.itemCount ||
        !identical(old.rows, widget.rows)) {
      _soon();
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  /// Reports once nothing has moved for [VisibleRows.settle].
  void _soon() {
    _timer?.cancel();
    _timer = Timer(widget.settle, _report);
  }

  void _report() {
    final controller = widget.controller;
    if (!mounted || !controller.hasClients || widget.itemCount == 0) return;
    final position = controller.position;
    if (!position.hasContentDimensions || !position.hasViewportDimension) {
      return;
    }
    final extent = widget.itemExtent;
    final top = position.pixels.clamp(0.0, double.infinity);
    final start = (top / extent).floor().clamp(0, widget.itemCount);
    final end = ((top + position.viewportDimension) / extent).ceil().clamp(
      start,
      widget.itemCount,
    );
    if (end > start) widget.onVisible(start, end);
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      // A taller or shorter window shows other rows, without a scroll.
      if (_height != null && _height != constraints.maxHeight) _soon();
      _height = constraints.maxHeight;
      return NotificationListener<ScrollNotification>(
        onNotification: (notification) {
          // Only the list's own scrolling, not a nested one's.
          if (notification.depth == 0) _soon();
          return false;
        },
        child: widget.child,
      );
    },
  );
}
