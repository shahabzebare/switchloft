// Screenshots of the thread spike for the pull request (spec P0-10, AC4):
// Arabic, English and mixed bubbles with formatting, an image and a voice
// placeholder, in light and dark, LTR and RTL. Rendered by the real macOS
// app. Run with `just spike-thread-shots`; the driver writes the PNGs to
// app/build/spike-screenshots/.
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/theme/theme.dart';
import 'package:switchloft/spikes/fixture_dir.dart';
import 'package:switchloft/spikes/thread/thread_screen.dart';
import 'package:switchloft/src/rust/api/spike.dart';

import 'spike_support.dart';

SpikeMessageDto _message(
  int pk,
  String body, {
  bool fromMe = false,
  String sender = '966500000002@c.us',
  SpikeMessageKind kind = SpikeMessageKind.text,
  SpikeReplyDto? reply,
  String? path,
  int? width,
  int? height,
  int? durationMs,
}) => SpikeMessageDto(
  pk: pk,
  sender: sender,
  fromMe: fromMe,
  ts: DateTime(2026, 11, 28, 9, pk * 3).millisecondsSinceEpoch ~/ 1000,
  body: body,
  kind: kind,
  reply: reply,
  mediaPath: path,
  width: width,
  height: height,
  durationMs: durationMs,
);

/// Newest first. Real fixture files for the image and the voice note.
List<SpikeMessageDto> _samples(String dir) {
  final image = Directory('$dir/media')
      .listSync()
      .whereType<File>()
      .map((f) => f.path)
      .firstWhere((p) => p.contains('1280x720-'));
  final voice = '$dir/../../voice/tone-5s.ogg';
  // The ones AC4 asks about are newest, so they fit the 800 px window.
  return [
    _message(
      12,
      'تمام 👍 الساعة *العاشرة* إذن',
      fromMe: true,
      reply: const SpikeReplyDto(
        pk: null,
        sender: '966500000002@c.us',
        body: 'Meeting at 10 tomorrow?',
        hasMedia: false,
      ),
    ),
    _message(
      11,
      'Hi all! The *draft* is ready: https://example.com/draft — '
      'comments by _Friday_ please, ~Thursday~',
      sender: '447700900123@c.us',
    ),
    _message(
      10,
      'مرحبا *بالجميع*! الاجتماع _غداً_ ~الساعة ٩~ الساعة ١٠ صباحاً',
    ),
    _message(
      9,
      'The file اسمه `report.pdf` is in the shared folder',
      sender: '447700900123@c.us',
    ),
    _message(
      8,
      'الملف اسمه report.pdf في المجلد المشترك على www.example.com/files',
      fromMe: true,
    ),
    _message(
      7,
      '',
      kind: SpikeMessageKind.voice,
      path: voice,
      durationMs: 5000,
    ),
    _message(
      6,
      'Photo from the site visit',
      sender: '447700900123@c.us',
      kind: SpikeMessageKind.image,
      path: image,
      width: 1280,
      height: 720,
    ),
    _message(
      5,
      'Agenda:\n1. Budget _review_\n2. *Launch* date\n> please bring the numbers',
      fromMe: true,
    ),
  ];
}

Future<String> _capture(WidgetTester tester, Key key) async {
  final boundary = tester.renderObject<RenderRepaintBoundary>(find.byKey(key));
  final image = await boundary.toImage(
    pixelRatio: tester.view.devicePixelRatio,
  );
  final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  return base64Encode(bytes!.buffer.asUint8List());
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('screenshots of the thread spike', (tester) async {
    await startApp(tester); // the 1280×800 window
    final dir = findFixtureDir();
    expect(dir, isNotNull, reason: 'run `just fixtures` first');
    final samples = _samples(dir!);
    const shot = ValueKey('shot');
    final shots = <String, String>{};

    for (final brightness in Brightness.values) {
      for (final direction in TextDirection.values) {
        await tester.pumpWidget(
          MaterialApp(
            key: UniqueKey(),
            debugShowCheckedModeBanner: false,
            theme: switchloftTheme(brightness),
            builder: (context, child) => RepaintBoundary(
              key: shot,
              child: Directionality(textDirection: direction, child: child!),
            ),
            home: ThreadSpikeScreen(source: SampleSource(samples)),
          ),
        );
        // Let the page arrive and the image decode.
        await pumpUntil(
          tester,
          () => find.byType(ThreadSpikeScreen).evaluate().isNotEmpty,
        );
        for (var i = 0; i < 20; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 50));
          await tester.pump();
        }
        shots['p0-10-${brightness.name}-${direction.name}'] = await _capture(
          tester,
          shot,
        );
      }
    }
    binding.reportData = {'screenshots': shots};
  });
}
