// Screenshots of the Inbox screen for the pull request (spec M3-09, AC6):
// the real macOS app on a FakeCoreApi with sample chats, a chat open, in
// light and dark, English left to right and Arabic right to left. Run with
// `just inbox-shots`; the driver writes the PNGs to
// app/build/spike-screenshots/.
import 'dart:convert';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/features/inbox/state/inbox_controller.dart';
import 'package:switchloft/features/settings/state/locale.dart';
import 'package:switchloft/features/settings/state/theme_mode.dart';

import 'inbox_support.dart';
import 'spike_support.dart';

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

  testWidgets('screenshots of the inbox', (tester) async {
    await startApp(tester); // the 1280×800 window
    final core = FakeCoreApi(
      servers: [
        fakeServer(),
        fakeServer(id: 'server-2', name: 'Home'),
      ],
      chats: inboxSampleChats(200, now: DateTime.now()),
      sessions: inboxSampleSessions,
    );
    const shot = ValueKey('shot');
    await tester.pumpWidget(
      RepaintBoundary(
        key: shot,
        child: ProviderScope(
          overrides: [coreApiProvider.overrideWithValue(core)],
          child: const SwitchloftApp(),
        ),
      ),
    );
    await pumpUntil(
      tester,
      () => find.byKey(const ValueKey('inbox-list-view')).evaluate().isNotEmpty,
    );
    final container = ProviderScope.containerOf(
      tester.element(find.byKey(const ValueKey('inbox-list-view'))),
    );
    container
        .read(inboxControllerProvider.notifier)
        .open(container.read(inboxControllerProvider).entries[2].chat);
    final shots = <String, String>{};
    for (final language in [AppLanguage.en, AppLanguage.ar]) {
      for (final mode in [ThemeMode.light, ThemeMode.dark]) {
        container.read(localeProvider.notifier).set(language);
        container.read(themeModeProvider.notifier).set(mode);
        await pumpFor(tester);
        shots['m3-09-inbox-${mode.name}-${language.name}'] = await _capture(
          tester,
          shot,
        );
      }
    }
    binding.reportData = {'screenshots': shots};
  });
}
