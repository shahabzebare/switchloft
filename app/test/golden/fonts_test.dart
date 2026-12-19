// The golden tests draw with the app's real fonts (spec M1-18, R7 and AC5),
// loaded by flutter_test_config.dart: not the test font, whose glyphs are
// boxes. Runs on every OS: it measures text, it compares no pixels.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/tokens.dart';

/// The width of [text] at 20 px in [family], with [fallback].
double _width(String text, String family, {List<String>? fallback}) {
  final painter = TextPainter(
    text: TextSpan(
      text: text,
      style: TextStyle(
        fontFamily: family,
        fontFamilyFallback: fallback,
        fontSize: 20,
      ),
    ),
    textDirection: TextDirection.ltr,
  )..layout();
  addTearDown(painter.dispose);
  return painter.width;
}

void main() {
  // A family that isn't loaded draws with the test font: every glyph a box
  // one em wide.
  const narrow = 'iiii';
  const arabic = 'اااا';
  late double boxes;
  setUp(() => boxes = _width(narrow, 'NoSuchFamily'));

  for (final family in [
    SwitchloftFonts.ui,
    SwitchloftFonts.heading,
    SwitchloftFonts.mono,
    SwitchloftFonts.arabic,
  ]) {
    test('$family is loaded', () {
      final text = family == SwitchloftFonts.arabic ? arabic : narrow;
      expect(_width(text, family), lessThan(boxes * 0.8));
    });
  }

  test('Arabic text in the UI font falls back to Noto Sans Arabic, not to '
      'boxes (AC5)', () {
    final inUi = _width(
      arabic,
      SwitchloftFonts.ui,
      fallback: const [SwitchloftFonts.arabic],
    );
    expect(inUi, lessThan(boxes * 0.8));
    expect(inUi, closeTo(_width(arabic, SwitchloftFonts.arabic), 0.01));
  });
}
