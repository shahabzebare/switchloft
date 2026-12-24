import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'app.dart';
import 'core/bridge/app_folders.dart';
import 'core/bridge/core_api.dart';
import 'core/bridge/core_providers.dart';
import 'core/window.dart';
import 'features/settings/data/licenses.dart';
import 'features/settings/state/startup_settings.dart';
import 'platform/window_activity.dart';

Future<void> main() => runSwitchloft();

/// Starts the core, then the app. Integration tests pass a [config] with
/// folders of their own, so they never see the user's servers or keychain.
Future<void> runSwitchloft({
  CoreApi core = const RustCoreApi(),
  InitConfig? config,
}) async {
  WidgetsFlutterBinding.ensureInitialized();
  final activity = WindowActivity(core);
  final app = await startSwitchloft(
    core,
    config ?? initConfigOfThisComputer(),
    activity: activity,
  );
  initWindow();
  // The window's focus, for the core's presence policy (spec M3-19, R1),
  // for as long as the app runs: nothing stops it.
  watchWindowFocus(activity);
  runApp(app);
}

/// Starts [core], reads what the first frame needs, and returns the app for
/// `runApp`.
///
/// The stored theme and language are read after `init` and before the first
/// frame, so the app never shows the wrong theme or direction first (spec
/// M1-19, R4). The privacy switches are read with them (spec M3-19, R7). If
/// the core didn't start, theme and language are as the system is, the
/// privacy switches are their defaults, and the app shows why it didn't. The
/// app tells [activity] about the user's input; without one it makes its own.
Future<Widget> startSwitchloft(
  CoreApi core,
  InitConfig config, {
  WindowActivity? activity,
}) async {
  registerAppLicenses();
  AppInfo? info;
  BridgeError? startError;
  try {
    info = await core.init(config);
  } on BridgeError catch (error) {
    // Shown on screen instead of crashing.
    startError = error;
  }
  final startup = info == null
      ? const StartupSettings()
      : await readStartupSettings(core);
  return ProviderScope(
    overrides: [
      coreApiProvider.overrideWithValue(core),
      coreStartErrorProvider.overrideWithValue(startError),
      appInfoProvider.overrideWithValue(info),
      startupSettingsProvider.overrideWithValue(startup),
      if (activity != null) windowActivityProvider.overrideWithValue(activity),
    ],
    child: const SwitchloftApp(),
  );
}
