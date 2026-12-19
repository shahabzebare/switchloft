@Tags(['golden'])
@TestOn('linux')
library;

import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/spikes/thread/bubbles.dart';
import 'package:switchloft/src/rust/api/spike.dart';

// P0-13 (#14), R1 to R3: mixed Arabic and English bubbles in both app
// directions, with the real fonts from assets/fonts/. Made and compared on
// Linux only, because text renders differently on each OS: CI's Linux job
// compares them, and CI's manual run with update_goldens makes them
// (--update-goldens; see ci.yml).
//
// The run takes the Windows path for emoji (R4), so the bundled flags font
// draws the flags. Other emoji show as boxes: the test renderer has no
// system emoji font, which draws them on every OS in the app.

const _fonts = {
  'Inter': [
    'Inter/Inter-Regular.ttf',
    'Inter/Inter-Medium.ttf',
    'Inter/Inter-SemiBold.ttf',
    'Inter/Inter-Bold.ttf',
  ],
  'NotoSansArabic': [
    'NotoSansArabic/NotoSansArabic-Regular.ttf',
    'NotoSansArabic/NotoSansArabic-Medium.ttf',
    'NotoSansArabic/NotoSansArabic-Bold.ttf',
  ],
  'JetBrainsMono': ['JetBrainsMono/JetBrainsMono-Regular.ttf'],
  'NotoColorEmojiFlags': ['NotoColorEmoji/NotoColorEmoji-flagsonly.ttf'],
  'MaterialIcons': <String>[],
};

/// Each case once received and once sent (R1).
const _cases = [
  'See you at ten',
  'صباح الخير، كيف حالك اليوم؟',
  'أرسلت لك الملف report.pdf قبل قليل',
  'The meeting is at مقهى النخيل tomorrow',
  'الاجتماع الساعة 10:30 في الغرفة 12، التفاصيل على https://example.com/ar مع @22222222202',
  'هذا *مهم جداً* و _عاجل_ و ~ملغى~ و `code`',
  'مبروك 🇸🇦 🇬🇧 🇮🇶 😀👍',
];

SpikeMessageDto _message(
  int pk,
  String body, {
  required bool fromMe,
  SpikeReplyDto? reply,
}) => SpikeMessageDto(
  pk: pk,
  sender: '2222222220${pk % 5}@c.us',
  fromMe: fromMe,
  ts: 1735603200 + pk * 60,
  body: body,
  kind: SpikeMessageKind.text,
  reply: reply,
  mediaPath: null,
  width: null,
  height: null,
  durationMs: null,
);

List<SpikeMessageDto> _messages() => [
  for (final (i, body) in _cases.indexed) ...[
    _message(2 * i + 1, body, fromMe: false),
    _message(2 * i + 2, body, fromMe: true),
  ],
  // A reply quote in the other script, both ways.
  _message(
    101,
    'Yes, I will bring it',
    fromMe: false,
    reply: const SpikeReplyDto(
      pk: 2,
      sender: '22222222203@c.us',
      body: 'هل ستحضر الملف معك؟',
      hasMedia: false,
    ),
  ),
  _message(
    102,
    'نعم، سأحضره معي',
    fromMe: true,
    reply: const SpikeReplyDto(
      pk: 1,
      sender: '22222222201@c.us',
      body: 'Will you bring the file?',
      hasMedia: false,
    ),
  ),
];

Future<void> _loadFonts() async {
  for (final MapEntry(key: family, value: files) in _fonts.entries) {
    final loader = FontLoader(family);
    final paths = family == 'MaterialIcons'
        ? [_materialIcons()]
        : [for (final file in files) 'assets/fonts/$file'];
    for (final path in paths) {
      final bytes = File(path).readAsBytesSync();
      loader.addFont(Future.value(ByteData.sublistView(bytes)));
    }
    await loader.load();
  }
}

/// The Material Icons font from the Flutter SDK, for the ticks.
String _materialIcons() =>
    '${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/'
    'material_fonts/MaterialIcons-Regular.otf';

void main() {
  setUpAll(_loadFonts);

  for (final brightness in Brightness.values) {
    for (final direction in TextDirection.values) {
      final name = '${brightness.name}_${direction.name}';
      testWidgets('mixed Arabic and English bubbles, $name (R1, R2, R3, AC1)', (
        tester,
      ) async {
        tester.view.physicalSize = const Size(720, 1500);
        tester.view.devicePixelRatio = 1;
        addTearDown(tester.view.reset);
        debugDefaultTargetPlatformOverride = TargetPlatform.windows;
        try {
          await tester.pumpWidget(
            MaterialApp(
              debugShowCheckedModeBanner: false,
              theme: switchloftTheme(brightness),
              home: Directionality(
                textDirection: direction,
                // A Material, as in the thread screen's Scaffold: without
                // one, Text gets the yellow-underlined fallback style.
                child: Material(
                  color: SpikeColors.background(brightness),
                  child: Column(
                    children: [
                      for (final m in _messages())
                        MessageBubble(message: m, maxWidth: 440),
                    ],
                  ),
                ),
              ),
            ),
          );
          await expectLater(
            find.byType(Column).first,
            matchesGoldenFile('rtl_bubbles/$name.png'),
          );
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }
  }
}
