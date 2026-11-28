import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';

void main() {
  Text textWithKey(WidgetTester tester, String key) =>
      tester.widget<Text>(find.byKey(ValueKey<String>(key)));

  testWidgets('app is titled Switchloft and shows the wordmark (R3, R9)', (
    tester,
  ) async {
    await tester.pumpWidget(const SwitchloftApp());

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.title, 'Switchloft');
    expect(find.text('Switchloft'), findsOneWidget);
  });

  testWidgets('placeholder lines use the brand fonts (R5, R9)', (tester) async {
    await tester.pumpWidget(const SwitchloftApp());

    expect(
      textWithKey(tester, 'wordmark').style?.fontFamily,
      'BricolageGrotesque',
    );
    expect(textWithKey(tester, 'wordmark').style?.fontWeight, FontWeight.w800);
    expect(textWithKey(tester, 'english').style?.fontFamily, 'Inter');
    expect(textWithKey(tester, 'arabic').style?.fontFamily, 'NotoSansArabic');
    expect(textWithKey(tester, 'arabic').textDirection, TextDirection.rtl);
    expect(textWithKey(tester, 'mono').style?.fontFamily, 'JetBrainsMono');
  });

  testWidgets('follows the system light or dark mode (R9)', (tester) async {
    await tester.pumpWidget(const SwitchloftApp());

    final app = tester.widget<MaterialApp>(find.byType(MaterialApp));
    expect(app.themeMode, ThemeMode.system);
    expect(app.theme?.brightness, Brightness.light);
    expect(app.darkTheme?.brightness, Brightness.dark);
  });
}
