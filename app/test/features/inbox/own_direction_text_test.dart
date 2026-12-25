// A chat's name and preview in their own direction (spec M3-09, R10; plan
// §5.5), at the start of the window's.
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/features/inbox/ui/own_direction_text.dart';

void main() {
  Future<Text> pump(
    WidgetTester tester,
    String text,
    TextDirection window,
  ) async {
    await tester.pumpWidget(
      Directionality(textDirection: window, child: OwnDirectionText(text)),
    );
    return tester.widget<Text>(find.byType(Text));
  }

  testWidgets('English in an Arabic window reads left to right, at the '
      "window's start", (tester) async {
    final text = await pump(tester, 'Dinner on Sunday?', TextDirection.rtl);
    expect(text.textDirection, TextDirection.ltr);
    expect(text.textAlign, TextAlign.end);
  });

  testWidgets('Arabic in an English window reads right to left, at the '
      "window's start", (tester) async {
    final text = await pump(tester, 'أنت: صورة', TextDirection.ltr);
    expect(text.textDirection, TextDirection.rtl);
    expect(text.textAlign, TextAlign.end);
  });

  testWidgets('a number reads left to right; text of the window keeps its '
      'start', (tester) async {
    final number = await pump(tester, '+1 555 000 1010', TextDirection.rtl);
    expect(number.textDirection, TextDirection.ltr);
    final arabic = await pump(tester, 'ليلى حسن', TextDirection.rtl);
    expect(arabic.textDirection, TextDirection.rtl);
    expect(arabic.textAlign, TextAlign.start);
    expect(arabic.maxLines, 1);
    expect(arabic.overflow, TextOverflow.ellipsis);
  });
}
