// DirectionalIcon (spec M1-18, R6 and AC4): direction-bearing icons point
// the other way in right-to-left layouts, Material icons and SVGs alike.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/widgets/directional_icon.dart';

/// A stand-in for an SVG picture: any widget that draws an arrow.
class _FakeSvg extends StatelessWidget {
  const _FakeSvg();

  @override
  Widget build(BuildContext context) =>
      const SizedBox.square(key: ValueKey('svg'), dimension: 24);
}

Future<void> _pump(WidgetTester tester, TextDirection direction, Widget icon) =>
    tester.pumpWidget(
      Directionality(
        textDirection: direction,
        child: Center(child: icon),
      ),
    );

/// Whether [finder]'s widget is drawn mirrored: its transform to the screen
/// flips the x axis.
bool _isMirrored(WidgetTester tester, Finder finder) {
  final box = tester.renderObject<RenderBox>(finder);
  final transform = box.getTransformTo(null);
  return transform.storage[0] < 0;
}

/// The glyph of the one icon on screen.
Finder get _glyph =>
    find.descendant(of: find.byType(Icon), matching: find.byType(RichText));

void main() {
  for (final direction in TextDirection.values) {
    final rtl = direction == TextDirection.rtl;

    testWidgets('the back icon is ${rtl ? '' : 'not '}mirrored in '
        '${direction.name} (AC4)', (tester) async {
      // Icons.arrow_back mirrors itself (matchTextDirection); it must not
      // be mirrored twice.
      await _pump(tester, direction, const DirectionalIcon(Icons.arrow_back));
      expect(_isMirrored(tester, _glyph), rtl);
    });

    testWidgets('an icon without matchTextDirection is '
        '${rtl ? '' : 'not '}mirrored in ${direction.name} (R6)', (
      tester,
    ) async {
      expect(Icons.keyboard_arrow_right.matchTextDirection, isFalse);
      await _pump(
        tester,
        direction,
        const DirectionalIcon(Icons.keyboard_arrow_right),
      );
      expect(_isMirrored(tester, _glyph), rtl);
    });

    testWidgets('an SVG is ${rtl ? '' : 'not '}mirrored in ${direction.name} '
        '(R6)', (tester) async {
      await _pump(tester, direction, const DirectionalIcon.custom(_FakeSvg()));
      expect(_isMirrored(tester, find.byKey(const ValueKey('svg'))), rtl);
    });
  }

  for (final icon in [
    Icons.arrow_back,
    Icons.arrow_forward,
    Icons.chevron_left,
    Icons.chevron_right,
    Icons.send,
    Icons.reply,
    Icons.keyboard_arrow_left,
    Icons.arrow_back_ios_new,
  ]) {
    testWidgets('icon ${icon.codePoint} is mirrored once in rtl (R6)', (
      tester,
    ) async {
      await _pump(tester, TextDirection.rtl, DirectionalIcon(icon));
      expect(_isMirrored(tester, _glyph), isTrue);
    });
  }

  testWidgets('size, color and label reach the icon', (tester) async {
    await _pump(
      tester,
      TextDirection.ltr,
      const DirectionalIcon(
        Icons.send,
        size: 18,
        color: Color(0xFF123456),
        semanticLabel: 'Send',
      ),
    );
    final icon = tester.widget<Icon>(find.byType(Icon));
    expect(icon.icon, Icons.send);
    expect(icon.size, 18);
    expect(icon.color, const Color(0xFF123456));
    expect(icon.semanticLabel, 'Send');
  });

  testWidgets('it follows a change of direction', (tester) async {
    const icon = DirectionalIcon(Icons.keyboard_arrow_right);
    await _pump(tester, TextDirection.ltr, icon);
    expect(_isMirrored(tester, _glyph), isFalse);
    await _pump(tester, TextDirection.rtl, icon);
    expect(_isMirrored(tester, _glyph), isTrue);
  });
}
