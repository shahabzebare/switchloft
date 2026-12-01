import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/spikes/emoji/emoji_flags_page.dart';

void main() {
  testWidgets('the flags page draws the flags with the system font, the '
      'bitmap font and the vector font (P0-13 R5, AC5)', (tester) async {
    await tester.pumpWidget(const MaterialApp(home: EmojiFlagsPage()));
    final families = {
      'flags-system': <String>[],
      'flags-bitmap': ['NotoColorEmojiFlags'],
      'flags-vector': ['NotoColorEmojiFlagsColrv1'],
    };
    for (final MapEntry(key: key, value: fallback) in families.entries) {
      final text = tester.widget<Text>(find.byKey(ValueKey(key)));
      expect(text.data, contains('🇸🇦'));
      expect(text.data, contains('🇬🇧'));
      expect(text.data, contains('🇮🇶'));
      expect(text.style!.fontFamilyFallback ?? const <String>[], fallback);
    }
  });
}
