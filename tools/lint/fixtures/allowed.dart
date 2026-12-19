// Fixture for tools/lint/check_directional.dart (spec M1-18, R4): nothing
// here breaks a rule, so the check must report nothing. Never compiled: only
// app/test/tool/check_directional_test.dart reads it.

// The directional forms.
final a1 = EdgeInsetsDirectional.only(start: 8, end: 4);
final a2 = EdgeInsetsDirectional.fromSTEB(1, 2, 3, 4);
final a3 = AlignmentDirectional.centerStart;
final a4 = AlignmentDirectional.bottomEnd;
final a5 = PositionedDirectional(start: 0, child: x);
final a6 = Positioned.directional(textDirection: d, end: 0, child: x);
final a7 = TextAlign.start;
final a8 = BorderRadiusDirectional.only(topStart: r, bottomEnd: r);
final a9 = BorderDirectional(start: side, end: side);

// Physical, but the same on both sides, or vertical only.
final b1 = EdgeInsets.only(top: 4, bottom: 4);
final b2 = EdgeInsets.symmetric(horizontal: 8);
final b3 = EdgeInsets.all(8);
final b4 = Alignment.center;
final b5 = Alignment.topCenter;
final b6 = Positioned.fill(child: x);
final b7 = Positioned(top: 0, bottom: 0, child: x);
final b8 = TextAlign.center;
final b9 = BorderRadius.vertical(top: r);
final b10 = BorderRadius.only(); // no corner at all
final b11 = Border(top: side, bottom: side);
final b12 = Border.all(color: c);
final b13 = RoundedRectangleBorder(side: side);
final b14 = OutlineInputBorder(borderSide: side);
final b15 = BorderSide(color: c);

// left: and right: deeper inside a call are not its own arguments.
final c1 = Positioned(top: 0, child: Foo(left: 1, right: 2));
final c2 = EdgeInsets.only(top: f(left: 1));
final c3 = Border(top: BorderSide(left: 1));

// Comments and strings never count: EdgeInsets.fromLTRB, Alignment.topLeft,
// TextAlign.left, Positioned(left: 0), Border(right: side).
/// Nor doc comments: `EdgeInsets.only(left: 8)`.
/* Nor block comments: BorderRadius.only(topLeft: r) */
final d1 = 'TextAlign.left and EdgeInsets.fromLTRB(1, 2, 3, 4)';
final d2 = "Alignment.centerRight // not a comment";
final d3 = '''
Positioned(left: 0)
''';
final d4 = r'Border(left: side)';

// Physical on purpose, with a reason.
final e1 = EdgeInsets.fromLTRB(0, 0, 0, 0); // rtl-ok: a ruler, always LTR
final e2 = Positioned(
  left: 0, // rtl-ok: follows the mouse pointer, which is physical
  child: x,
);
final e3 = Positioned( // rtl-ok: a tooltip at the pointer
  left: 0,
  child: x,
);
final e4 = Alignment.topLeft; // rtl-ok: a painter's origin
