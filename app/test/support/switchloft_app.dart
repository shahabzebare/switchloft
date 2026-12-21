// Starts the whole app in a widget test, on a FakeCoreApi. Not a test file.
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:switchloft/app.dart';
import 'package:switchloft/core/bridge/core_api.dart';
import 'package:switchloft/core/bridge/core_providers.dart';
import 'package:switchloft/core/bridge/fake_core_api.dart';
import 'package:switchloft/core/links.dart';
import 'package:switchloft/core/window.dart';
import 'package:switchloft/features/settings/state/startup_settings.dart';
import 'package:switchloft/spikes/spike_flags.dart';

/// Pumps [SwitchloftApp] as `runSwitchloft` starts it, in a new window's
/// size, and returns its providers. The first list of servers has come back
/// when it returns. [appInfo] is what the core's init said. Links go to
/// [openLink], never to a browser. [startup] is what `startSwitchloft` read
/// from the stored settings.
Future<ProviderContainer> pumpSwitchloft(
  WidgetTester tester, {
  CoreApi? core,
  BridgeError? startError,
  AppInfo? appInfo,
  LinkOpener? openLink,
  bool showSpikes = false,
  StartupSettings startup = const StartupSettings(),
}) async {
  tester.view.physicalSize = kDefaultWindowSize;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        coreApiProvider.overrideWithValue(core ?? FakeCoreApi()),
        coreStartErrorProvider.overrideWithValue(startError),
        appInfoProvider.overrideWithValue(appInfo),
        linkOpenerProvider.overrideWithValue(openLink ?? (_) async => false),
        showSpikesProvider.overrideWithValue(showSpikes),
        startupSettingsProvider.overrideWithValue(startup),
      ],
      child: const SwitchloftApp(),
    ),
  );
  await tester.pump();
  return tester.container();
}
