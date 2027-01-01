import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/emoji_font.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

void main() {
  const platforms = [
    TargetPlatform.windows,
    TargetPlatform.macOS,
    TargetPlatform.linux,
  ];
  for (final platform in platforms) {
    final windows = platform == TargetPlatform.windows;
    testWidgets('the emoji font is in the fallback list '
        '${windows ? 'on' : 'not on'} ${platform.name} (R4, AC3)', (
      tester,
    ) async {
      debugDefaultTargetPlatformOverride = platform;
      try {
        final theme = switchloftTheme(Brightness.light);
        final themeFallback =
            theme.textTheme.bodyMedium!.fontFamilyFallback ?? const [];
        expect(themeFallback.contains(emojiFontFamily), windows);

        late TextStyle bubble;
        await tester.pumpWidget(
          MaterialApp(
            theme: theme,
            home: Builder(
              builder: (context) {
                bubble = bubbleTextStyle(context);
                return const SizedBox();
              },
            ),
          ),
        );
        expect(
          bubble.fontFamilyFallback,
          windows ? ['NotoSansArabic', emojiFontFamily] : ['NotoSansArabic'],
        );
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }
}
