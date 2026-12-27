// Screenshots of the thread for the pull request (spec M3-10): the real
// macOS app on a FakeCoreApi with a generated chat, a date separator and
// the scroll-to-bottom button with new messages in view, in light and
// dark, English left to right and Arabic right to left. Run with
// `just thread-shots`; the driver writes the PNGs to
// app/build/spike-screenshots/.
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';

import 'spike_support.dart';
import 'thread_support.dart';

Future<String> _capture(WidgetTester tester) async {
  final boundary = tester.renderObject<RenderRepaintBoundary>(
    find.byKey(threadShotKey),
  );
  final image = await boundary.toImage(
    pixelRatio: tester.view.devicePixelRatio,
  );
  final bytes = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  return base64Encode(bytes!.buffer.asUint8List());
}

void main() {
  final binding = IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('screenshots of the thread', (tester) async {
    final core = await openSampleThread(tester, threadSampleHistory(400));
    // Up a little, past a day's separator, and three new messages below.
    final position = threadPosition(tester);
    position.jumpTo(position.pixels + 700);
    await pumpFor(tester);
    final history = core.history[threadSampleChat.chat]!;
    final pks = <int>[];
    for (var i = 0; i < 3; i++) {
      final last = history.last;
      history.add(
        fakeMessage(
          pk: last.pk + 1,
          ts: last.ts + 30,
          body: 'New ${i + 1}',
          chatId: threadSampleChat.chat.chatId,
        ),
      );
      pks.add(last.pk + 1);
    }
    core.push([fakeMessagesChanged(threadSampleChat.chat, pks)]);
    await pumpFor(tester);
    expect(find.byKey(const ValueKey('scroll-to-bottom')), findsOneWidget);

    final providers = container(tester);
    final shots = <String, String>{};
    for (final language in [AppLanguage.en, AppLanguage.ar]) {
      for (final mode in [ThemeMode.light, ThemeMode.dark]) {
        providers.read(localeProvider.notifier).set(language);
        providers.read(themeModeProvider.notifier).set(mode);
        await pumpFor(tester);
        shots['m3-10-thread-${mode.name}-${language.name}'] = await _capture(
          tester,
        );
      }
    }
    binding.reportData = {'screenshots': shots};
  });
}
