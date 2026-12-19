// Fixture for tools/lint/check_directional.dart (spec M1-18, AC3). Each line
// marked "banned: <rule>" breaks that rule, and the check must report it on
// that line with that rule's id; no other line may be reported. Never
// compiled: only app/test/tool/check_directional_test.dart reads it.

// EdgeInsets.only with left or right.
final a1 = EdgeInsets.only(left: 8); // banned: edge-insets-only
final a2 = const EdgeInsets.only(top: 4, right: 8); // banned: edge-insets-only
final a3 = EdgeInsets.only(left: 8, right: 8); // banned: edge-insets-only
final a4 = EdgeInsets.only(
  top: 4,
  left: 8, // banned: edge-insets-only
);

// EdgeInsets.fromLTRB.
final b1 = EdgeInsets.fromLTRB(1, 2, 3, 4); // banned: edge-insets-ltrb
final b2 = const EdgeInsets.fromLTRB(4, 4, 4, 4); // banned: edge-insets-ltrb

// Alignment's left and right constants.
final c1 = Alignment.centerLeft; // banned: alignment-side
final c2 = Alignment.centerRight; // banned: alignment-side
final c3 = Alignment.topLeft; // banned: alignment-side
final c4 = Alignment.topRight; // banned: alignment-side
final c5 = Alignment.bottomLeft; // banned: alignment-side
final c6 = Alignment.bottomRight; // banned: alignment-side
final c7 = Align(alignment: Alignment.centerRight, child: x); // banned: alignment-side

// Positioned with left or right.
final d1 = Positioned(left: 0, child: x); // banned: positioned-side
final d2 = Positioned(
  top: 0,
  right: 0, // banned: positioned-side
  child: x,
);
final d3 = AnimatedPositioned(left: 0, duration: t, child: x); // banned: positioned-side

// TextAlign.left and TextAlign.right.
final e1 = TextAlign.left; // banned: text-align-side
final e2 = Text('x', textAlign: TextAlign.right); // banned: text-align-side

// BorderRadius.only with a left or right corner.
final f1 = BorderRadius.only(topLeft: r); // banned: border-radius-side
final f2 = BorderRadius.only(topRight: r); // banned: border-radius-side
final f3 = BorderRadius.only(bottomLeft: r); // banned: border-radius-side
final f4 = BorderRadius.only(
  bottomRight: r, // banned: border-radius-side
);

// Border with left or right.
final g1 = Border(left: side); // banned: border-side
final g2 = Border(top: side, right: side); // banned: border-side
final g3 = Border(
  bottom: side,
  right: BorderSide(color: c), // banned: border-side
);
