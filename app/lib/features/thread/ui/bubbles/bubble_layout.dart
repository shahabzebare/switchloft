import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

/// A bubble's content above its meta line (time, "Edited" and ticks) at
/// the end (spec M3-11, R5): as wide as the wider of the two, so a short
/// message keeps its meta line inside the bubble, and never wider than the
/// bubble may be. The content sits at the start. No intrinsic layout, as
/// the P0-10 spike's bubble.
class BubbleLayout extends MultiChildRenderObjectWidget {
  /// [content] above [meta].
  BubbleLayout({super.key, required Widget content, required Widget meta})
    : super(children: [content, meta]);

  @override
  RenderObject createRenderObject(BuildContext context) =>
      RenderBubbleLayout(Directionality.of(context));

  @override
  void updateRenderObject(
    BuildContext context,
    RenderBubbleLayout renderObject,
  ) => renderObject.textDirection = Directionality.of(context);
}

/// Where [RenderBubbleLayout] puts a child.
class BubbleLayoutParentData extends ContainerBoxParentData<RenderBox> {}

/// The render box of [BubbleLayout].
class RenderBubbleLayout extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, BubbleLayoutParentData>,
        RenderBoxContainerDefaultsMixin<RenderBox, BubbleLayoutParentData> {
  /// A layout whose start is the side of [_textDirection].
  RenderBubbleLayout(this._textDirection);

  TextDirection _textDirection;

  /// Which side is the start.
  TextDirection get textDirection => _textDirection;
  set textDirection(TextDirection value) {
    if (value == _textDirection) return;
    _textDirection = value;
    markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! BubbleLayoutParentData) {
      child.parentData = BubbleLayoutParentData();
    }
  }

  (RenderBox, RenderBox) get _children {
    final content = firstChild!;
    return (content, childAfter(content)!);
  }

  Size _sizeFor(Size content, Size meta, BoxConstraints constraints) =>
      constraints.constrain(
        Size(math.max(content.width, meta.width), content.height + meta.height),
      );

  @override
  Size computeDryLayout(covariant BoxConstraints constraints) {
    final (content, meta) = _children;
    final loose = constraints.loosen();
    return _sizeFor(
      content.getDryLayout(loose),
      meta.getDryLayout(loose),
      constraints,
    );
  }

  @override
  void performLayout() {
    final (content, meta) = _children;
    final loose = constraints.loosen();
    content.layout(loose, parentUsesSize: true);
    meta.layout(loose, parentUsesSize: true);
    size = _sizeFor(content.size, meta.size, constraints);
    final rtl = _textDirection == TextDirection.rtl;
    (content.parentData! as BubbleLayoutParentData).offset = Offset(
      rtl ? size.width - content.size.width : 0,
      0,
    );
    (meta.parentData! as BubbleLayoutParentData).offset = Offset(
      rtl ? 0 : size.width - meta.size.width,
      content.size.height,
    );
  }

  @override
  double computeMinIntrinsicWidth(double height) {
    final (content, meta) = _children;
    return math.max(
      content.getMinIntrinsicWidth(double.infinity),
      meta.getMinIntrinsicWidth(double.infinity),
    );
  }

  @override
  double computeMaxIntrinsicWidth(double height) {
    final (content, meta) = _children;
    return math.max(
      content.getMaxIntrinsicWidth(double.infinity),
      meta.getMaxIntrinsicWidth(double.infinity),
    );
  }

  @override
  double computeMinIntrinsicHeight(double width) {
    final (content, meta) = _children;
    return content.getMinIntrinsicHeight(width) +
        meta.getMinIntrinsicHeight(width);
  }

  @override
  double computeMaxIntrinsicHeight(double width) {
    final (content, meta) = _children;
    return content.getMaxIntrinsicHeight(width) +
        meta.getMaxIntrinsicHeight(width);
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);
}
