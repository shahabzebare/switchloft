import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import 'app.dart';
import 'core/bridge/app_folders.dart';
import 'core/bridge/core_api.dart';
import 'core/bridge/core_providers.dart';
import 'core/window.dart';

Future<void> main() => runSwitchloft();

/// Starts the core, then the app. Integration tests pass a [config] with
/// folders of their own, so they never see the user's servers or keychain.
Future<void> runSwitchloft({
  CoreApi core = const RustCoreApi(),
  InitConfig? config,
}) async {
  WidgetsFlutterBinding.ensureInitialized();
  final app = await startSwitchloft(core, config ?? initConfigOfThisComputer());
  initWindow();
  runApp(app);
}

/// Starts [core], and returns the app for `runApp`.
Future<Widget> startSwitchloft(CoreApi core, InitConfig config) async {
  BridgeError? startError;
  try {
    await core.init(config);
  } on BridgeError catch (error) {
    // Shown on screen instead of crashing.
    startError = error;
  }
  return ProviderScope(
    overrides: [
      coreApiProvider.overrideWithValue(core),
      coreStartErrorProvider.overrideWithValue(startError),
    ],
    child: const SwitchloftApp(),
  );
}
