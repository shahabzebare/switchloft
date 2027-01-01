@Tags(['golden'])
@TestOn('linux')
library;

import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/l10n/l10n.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/core/theme/tokens.dart';
import 'package:switchloft/features/thread/ui/bubbles/text_bubble.dart';

// P0-13 (#14), R1 to R3: mixed Arabic and English bubbles in both app
// directions, with the real fonts from assets/fonts/. Since M3-10 (#73) they
// are the production TextBubble on MessageDtos. Since M3-11 (#74) they show
// its bubble colors (R12) and ticks (R8), so they differ from the P0-10
// spike's images. Made and compared on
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

/// The sender of message [pk]: one of five numbers, as the core names them.
PersonDto _sender(int pk) => PersonDto(
  id: '2222222220${pk % 5}@c.us',
  displayName: '+2222222220${pk % 5}',
);

MessageDto _message(
  int pk,
  String body, {
  required bool fromMe,
  QuotedDto? quoted,
}) => MessageDto(
  pk: pk,
  msgId: '${fromMe ? 'true' : 'false'}_22222222222@c.us_M$pk',
  fromMe: fromMe,
  sender: _sender(pk),
  ts: 1735603200 + pk * 60,
  kind: MessageKindDto.text,
  body: body,
  mentions: const [],
  // Delivered, so own bubbles have the spike's two ticks.
  ack: fromMe ? AckDto.device : null,
  failed: false,
  edited: false,
  revoked: false,
  quoted: quoted,
  reactions: const [],
);

List<MessageDto> _messages() => [
  for (final (i, body) in _cases.indexed) ...[
    _message(2 * i + 1, body, fromMe: false),
    _message(2 * i + 2, body, fromMe: true),
  ],
  // A reply quote in the other script, both ways.
  _message(
    101,
    'Yes, I will bring it',
    fromMe: false,
    quoted: const QuotedDto(
      senderName: '+22222222203',
      body: 'هل ستحضر الملف معك؟',
      kind: MessageKindDto.text,
    ),
  ),
  _message(
    102,
    'نعم، سأحضره معي',
    fromMe: true,
    quoted: const QuotedDto(
      senderName: '+22222222201',
      body: 'Will you bring the file?',
      kind: MessageKindDto.text,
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
              // The bubbles' strings ("Edited", their Semantics labels).
              localizationsDelegates: appLocalizationsDelegates,
              supportedLocales: AppLocalizations.supportedLocales,
              home: Directionality(
                textDirection: direction,
                // A Material, as around the thread: without one, Text gets
                // the yellow-underlined fallback style.
                child: Material(
                  color: SwitchloftColors.of(brightness).chatBg,
                  child: Column(
                    children: [
                      for (final m in _messages())
                        TextBubble(message: m, maxWidth: 440),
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
